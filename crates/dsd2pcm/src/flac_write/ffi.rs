//! The libFLAC boundary of the FLAC writer: the only `unsafe` of feature `flac-encode`.
//!
//! [`Encoder`] owns a `FLAC__StreamEncoder`, the Vorbis comment block it was given and the
//! output sink the C callbacks write to. Every callback runs under `catch_unwind`; an I/O
//! error or a panic is stored in the sink and reported to libFLAC as a fatal status, and
//! the caller takes it from [`Encoder::take_error`].
#![allow(unsafe_code)]

use libflac_sys as sys;
use std::ffi::c_void;
use std::io::{self, Seek, SeekFrom, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::{self, NonNull};

/// The output the callbacks write to, and the first failure they met.
struct Sink<W> {
    w: W,
    error: Option<io::Error>,
}

impl<W> Sink<W> {
    fn fail(&mut self, e: io::Error) {
        if self.error.is_none() {
            self.error = Some(e);
        }
    }
}

/// What the encoder stopped on, for an error message. Never a libFLAC string.
#[derive(Debug)]
pub(super) enum Failure {
    /// The sink failed (or panicked); the error is the first one stored.
    Io(io::Error),
    /// libFLAC refused: its state number.
    Encoder(u32),
}

/// Settings of one encoder, all checked by the caller.
pub(super) struct Config<'a> {
    pub bits: u32,
    pub channels: u32,
    pub rate: u32,
    pub compression: u32,
    pub verify: bool,
    /// The Vorbis comment block's vendor string.
    pub vendor: &'a [u8],
    /// `KEY=value` entries, in order.
    pub comments: &'a [Vec<u8>],
}

/// A libFLAC stream encoder writing to `W`.
pub(super) struct Encoder<W: Write + Seek> {
    enc: NonNull<sys::FLAC__StreamEncoder>,
    comment: NonNull<sys::FLAC__StreamMetadata>,
    sink: NonNull<Sink<W>>,
    /// `finish` has run (the stream is complete and STREAMINFO written).
    finished: bool,
}

// SAFETY: the encoder, the metadata object and the sink are owned by this value alone (no
// other pointer to them exists outside libFLAC, which only uses them inside our calls), and
// libFLAC keeps no thread-local state. `W: Send` is what moving the sink needs.
unsafe impl<W: Write + Seek + Send> Send for Encoder<W> {}

fn entry(bytes: &[u8]) -> Option<sys::FLAC__StreamMetadata_VorbisComment_Entry> {
    Some(sys::FLAC__StreamMetadata_VorbisComment_Entry {
        length: u32::try_from(bytes.len()).ok()?,
        entry: bytes.as_ptr().cast_mut(),
    })
}

impl<W: Write + Seek> Encoder<W> {
    /// Creates and initialises an encoder that writes the stream header to `w` at once.
    pub(super) fn new(w: W, cfg: &Config<'_>) -> Result<Self, (W, Failure)> {
        let sink = Box::new(Sink { w, error: None });
        let sink = NonNull::from(Box::leak(sink));
        // Gives the sink back with the failure, freeing everything made so far.
        let give_back = |sink: NonNull<Sink<W>>, f: Failure| {
            // SAFETY: `sink` came from `Box::leak` above and is not used again.
            let mut s = unsafe { Box::from_raw(sink.as_ptr()) };
            let f = match s.error.take() {
                Some(e) => Failure::Io(e),
                None => f,
            };
            (s.w, f)
        };
        // SAFETY: plain constructors; a null result is handled.
        let enc = unsafe { sys::FLAC__stream_encoder_new() };
        let Some(enc) = NonNull::new(enc) else {
            return Err(give_back(sink, Failure::Encoder(u32::MAX)));
        };
        // SAFETY: as above.
        let comment =
            unsafe { sys::FLAC__metadata_object_new(sys::FLAC__METADATA_TYPE_VORBIS_COMMENT) };
        let Some(comment) = NonNull::new(comment) else {
            // SAFETY: `enc` was just created and is not used again.
            unsafe { sys::FLAC__stream_encoder_delete(enc.as_ptr()) };
            return Err(give_back(sink, Failure::Encoder(u32::MAX)));
        };
        let mut this = Encoder {
            enc,
            comment,
            sink,
            finished: false,
        };
        match this.init(cfg) {
            Ok(()) => Ok(this),
            Err(f) => {
                // No stream was started: free the libFLAC objects, then the sink is ours.
                let sink = this.sink;
                // SAFETY: `this` is forgotten right after, so nothing frees them twice.
                unsafe { this.free_objects() };
                std::mem::forget(this);
                Err(give_back(sink, f))
            }
        }
    }

    fn init(&mut self, cfg: &Config<'_>) -> Result<(), Failure> {
        let enc = self.enc.as_ptr();
        let state = |enc: *mut sys::FLAC__StreamEncoder| {
            // SAFETY: `enc` is the live encoder of `self`.
            Failure::Encoder(unsafe { sys::FLAC__stream_encoder_get_state(enc) })
        };
        let bad = |ok: sys::FLAC__bool| if ok != 0 { Ok(()) } else { Err(()) };
        // SAFETY (this block): `enc` and the comment object are live and owned by `self`; the
        // entries point into `cfg`, which outlives the calls and is copied (`copy = 1`).
        unsafe {
            let c = self.comment.as_ptr();
            let vendor = entry(cfg.vendor).ok_or(Failure::Encoder(u32::MAX))?;
            bad(sys::FLAC__metadata_object_vorbiscomment_set_vendor_string(
                c, vendor, 1,
            ))
            .map_err(|()| Failure::Encoder(u32::MAX))?;
            for line in cfg.comments {
                let e = entry(line).ok_or(Failure::Encoder(u32::MAX))?;
                bad(sys::FLAC__metadata_object_vorbiscomment_append_comment(
                    c, e, 1,
                ))
                .map_err(|()| Failure::Encoder(u32::MAX))?;
            }
            bad(sys::FLAC__stream_encoder_set_channels(enc, cfg.channels))
                .map_err(|()| state(enc))?;
            bad(sys::FLAC__stream_encoder_set_bits_per_sample(enc, cfg.bits))
                .map_err(|()| state(enc))?;
            bad(sys::FLAC__stream_encoder_set_sample_rate(enc, cfg.rate))
                .map_err(|()| state(enc))?;
            bad(sys::FLAC__stream_encoder_set_compression_level(
                enc,
                cfg.compression,
            ))
            .map_err(|()| state(enc))?;
            bad(sys::FLAC__stream_encoder_set_verify(
                enc,
                sys::FLAC__bool::from(cfg.verify),
            ))
            .map_err(|()| state(enc))?;
            let mut blocks = [c];
            bad(sys::FLAC__stream_encoder_set_metadata(
                enc,
                blocks.as_mut_ptr(),
                1,
            ))
            .map_err(|()| state(enc))?;
            let status = sys::FLAC__stream_encoder_init_stream(
                enc,
                Some(write_cb::<W>),
                Some(seek_cb::<W>),
                Some(tell_cb::<W>),
                None,
                self.sink.as_ptr().cast::<c_void>(),
            );
            if status != sys::FLAC__STREAM_ENCODER_INIT_STATUS_OK {
                return match (*self.sink.as_ptr()).error.take() {
                    Some(e) => Err(Failure::Io(e)),
                    None => Err(Failure::Encoder(status)),
                };
            }
        }
        Ok(())
    }

    /// Encodes `frames` frames of interleaved samples.
    pub(super) fn process(&mut self, samples: &[i32], frames: u32) -> Result<(), Failure> {
        debug_assert!(samples.len() as u64 >= u64::from(frames));
        // SAFETY: `samples` holds `frames` frames of the channel count the caller checked
        // (the caller passes `frames * channels` values); the encoder is live.
        let ok = unsafe {
            sys::FLAC__stream_encoder_process_interleaved(
                self.enc.as_ptr(),
                samples.as_ptr(),
                frames,
            )
        };
        self.result(ok)
    }

    /// Ends the stream: last frame, STREAMINFO with the total and the MD5.
    pub(super) fn finish(&mut self) -> Result<(), Failure> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        // SAFETY: the encoder is live and initialised.
        let ok = unsafe { sys::FLAC__stream_encoder_finish(self.enc.as_ptr()) };
        self.result(ok)
    }

    fn result(&mut self, ok: sys::FLAC__bool) -> Result<(), Failure> {
        if let Some(e) = self.take_error() {
            return Err(Failure::Io(e));
        }
        if ok != 0 {
            return Ok(());
        }
        // SAFETY: the encoder is live.
        Err(Failure::Encoder(unsafe {
            sys::FLAC__stream_encoder_get_state(self.enc.as_ptr())
        }))
    }

    fn take_error(&mut self) -> Option<io::Error> {
        // SAFETY: the sink is live and only touched by callbacks inside our calls.
        unsafe { (*self.sink.as_ptr()).error.take() }
    }

    /// The sink, for `flush` and the like.
    pub(super) fn writer_mut(&mut self) -> &mut W {
        // SAFETY: the sink is live; no libFLAC call is running while `&mut self` is held.
        unsafe { &mut (*self.sink.as_ptr()).w }
    }

    /// Deletes the encoder (which finishes an unfinished stream) and the comment block.
    ///
    /// # Safety
    /// Called once, and `self` is not used afterwards except to be forgotten.
    unsafe fn free_objects(&mut self) {
        // SAFETY: both objects are live and owned here. The sink they may still write to
        // is alive: it is freed after this call, by `into_writer` or `drop`.
        unsafe {
            sys::FLAC__stream_encoder_delete(self.enc.as_ptr());
            sys::FLAC__metadata_object_delete(self.comment.as_ptr());
        }
    }

    /// Frees the encoder and returns the writer. `finish` should have run.
    pub(super) fn into_writer(mut self) -> W {
        let sink = self.sink;
        // SAFETY: `self` is forgotten right after.
        unsafe { self.free_objects() };
        std::mem::forget(self);
        // SAFETY: from `Box::leak` in `new`; the objects that used it are gone.
        unsafe { Box::from_raw(sink.as_ptr()) }.w
    }
}

impl<W: Write + Seek> Drop for Encoder<W> {
    fn drop(&mut self) {
        // SAFETY: called once, from drop; the sink is freed after the objects.
        unsafe {
            self.free_objects();
            drop(Box::from_raw(self.sink.as_ptr()));
        }
    }
}

/// Runs `f` on the sink behind `data`, storing a panic or an error as the sink's failure.
///
/// # Safety
/// `data` is the sink pointer given to `init_stream`, live during the call.
unsafe fn with_sink<W, T>(
    data: *mut c_void,
    on_fail: T,
    f: impl FnOnce(&mut W) -> io::Result<T>,
) -> T {
    // SAFETY: by the contract above; libFLAC calls the callbacks one at a time.
    let sink = unsafe { &mut *data.cast::<Sink<W>>() };
    if sink.error.is_some() {
        return on_fail;
    }
    match catch_unwind(AssertUnwindSafe(|| f(&mut sink.w))) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            sink.fail(e);
            on_fail
        }
        Err(_) => {
            sink.fail(io::Error::other("panic in the output writer"));
            on_fail
        }
    }
}

unsafe extern "C" fn write_cb<W: Write + Seek>(
    _enc: *const sys::FLAC__StreamEncoder,
    buffer: *const sys::FLAC__byte,
    bytes: usize,
    _samples: u32,
    _frame: u32,
    data: *mut c_void,
) -> sys::FLAC__StreamEncoderWriteStatus {
    // SAFETY: libFLAC gives `bytes` readable bytes at `buffer` (null only with 0 bytes).
    let buf: &[u8] = if bytes == 0 || buffer.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(buffer, bytes) }
    };
    // SAFETY: `data` is the sink given to `init_stream`.
    unsafe {
        with_sink::<W, _>(
            data,
            sys::FLAC__STREAM_ENCODER_WRITE_STATUS_FATAL_ERROR,
            |w| {
                w.write_all(buf)?;
                Ok(sys::FLAC__STREAM_ENCODER_WRITE_STATUS_OK)
            },
        )
    }
}

unsafe extern "C" fn seek_cb<W: Write + Seek>(
    _enc: *const sys::FLAC__StreamEncoder,
    offset: u64,
    data: *mut c_void,
) -> sys::FLAC__StreamEncoderSeekStatus {
    // SAFETY: `data` is the sink given to `init_stream`.
    unsafe {
        with_sink::<W, _>(data, sys::FLAC__STREAM_ENCODER_SEEK_STATUS_ERROR, |w| {
            w.seek(SeekFrom::Start(offset))?;
            Ok(sys::FLAC__STREAM_ENCODER_SEEK_STATUS_OK)
        })
    }
}

unsafe extern "C" fn tell_cb<W: Write + Seek>(
    _enc: *const sys::FLAC__StreamEncoder,
    offset: *mut u64,
    data: *mut c_void,
) -> sys::FLAC__StreamEncoderTellStatus {
    // SAFETY: `data` is the sink given to `init_stream`.
    let pos = unsafe { with_sink::<W, _>(data, None, |w| w.stream_position().map(Some)) };
    match pos {
        Some(p) if !offset.is_null() => {
            // SAFETY: libFLAC passes a valid out pointer.
            unsafe { ptr::write(offset, p) };
            sys::FLAC__STREAM_ENCODER_TELL_STATUS_OK
        }
        _ => sys::FLAC__STREAM_ENCODER_TELL_STATUS_ERROR,
    }
}
