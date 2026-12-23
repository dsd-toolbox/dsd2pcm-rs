//! The one table of channel layouts: DSF channel type, `WAVE_FORMAT_EXTENSIBLE` channel
//! mask and channel count, for the seven layouts the DSF specification (version 1.01,
//! "channel type") defines.
//!
//! | Layout | DSF type | Channels, in the order of the mask's bits | WAV mask |
//! |---|---|---|---|
//! | [`Layout::Mono`] | 1 | C | 0x04 |
//! | [`Layout::Stereo`] | 2 | FL FR | 0x03 |
//! | [`Layout::Front3`] | 3 | FL FR C | 0x07 |
//! | [`Layout::Quad`] | 4 | FL FR BL BR | 0x33 |
//! | [`Layout::FrontLfe`] | 5 | FL FR C LFE | 0x0F |
//! | [`Layout::Five`] | 6 | FL FR C BL BR | 0x37 |
//! | [`Layout::FivePointOne`] | 7 | FL FR C LFE BL BR | 0x3F |
//!
//! Four channels have **two** layouts, [`Layout::Quad`] (type 4) and [`Layout::FrontLfe`]
//! (type 5), and the count alone does not say which. A Super Audio CD area does not say
//! either: its table of contents defines a loudspeaker layout only for 2 channels (stereo),
//! 5 channels (3/2) and 6 channels (3/2 and LFE), so a four-channel area has none. A caller
//! that knows the speakers (DSDIFF channel IDs, a WAV channel mask, a disc's own layout)
//! passes them ([`Layout::from_wav_mask`], [`Layout::from_dsf_type`]); one that knows only
//! the count gets [`Layout::for_count`], which is quad for four channels.

/// A channel layout of the DSF specification. See the [module](self) table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Layout {
    /// Mono, centre.
    Mono,
    /// Stereo, front left and right.
    Stereo,
    /// Three channels: front left, right and centre.
    Front3,
    /// Quad: front left and right, back left and right (DSF type 4).
    Quad,
    /// Four channels: front left, right, centre and LFE (DSF type 5).
    FrontLfe,
    /// Five channels: front left, right, centre, back left and right.
    Five,
    /// 5.1: front left, right, centre, LFE, back left and right.
    FivePointOne,
}

/// The layouts, in the order of their DSF types (1 to 7).
const LAYOUTS: [Layout; 7] = [
    Layout::Mono,
    Layout::Stereo,
    Layout::Front3,
    Layout::Quad,
    Layout::FrontLfe,
    Layout::Five,
    Layout::FivePointOne,
];

impl Layout {
    /// The DSF channel type, 1 to 7.
    pub fn dsf_type(self) -> u32 {
        LAYOUTS
            .iter()
            .position(|&l| l == self)
            .map_or(0, |i| i as u32 + 1)
    }

    /// The `WAVE_FORMAT_EXTENSIBLE` channel mask (FL 0x1, FR 0x2, FC 0x4, LFE 0x8, BL 0x10,
    /// BR 0x20); the channels are in the order of its bits.
    pub fn wav_mask(self) -> u32 {
        match self {
            Layout::Mono => 0x04,
            Layout::Stereo => 0x03,
            Layout::Front3 => 0x07,
            Layout::Quad => 0x33,
            Layout::FrontLfe => 0x0F,
            Layout::Five => 0x37,
            Layout::FivePointOne => 0x3F,
        }
    }

    /// The number of channels.
    pub fn channels(self) -> u16 {
        self.wav_mask().count_ones() as u16
    }

    /// The layout of a DSF channel type (1 to 7).
    pub fn from_dsf_type(channel_type: u32) -> Option<Layout> {
        LAYOUTS
            .get(usize::try_from(channel_type.checked_sub(1)?).ok()?)
            .copied()
    }

    /// The layout whose mask is exactly `mask`.
    pub fn from_wav_mask(mask: u32) -> Option<Layout> {
        LAYOUTS.iter().copied().find(|l| l.wav_mask() == mask)
    }

    /// The layout used when only the channel count is known: the layout of that many
    /// channels, quad for four (see the [module](self) text), `None` outside 1 to 6.
    pub fn for_count(channels: u16) -> Option<Layout> {
        match channels {
            1 => Some(Layout::Mono),
            2 => Some(Layout::Stereo),
            3 => Some(Layout::Front3),
            4 => Some(Layout::Quad),
            5 => Some(Layout::Five),
            6 => Some(Layout::FivePointOne),
            _ => None,
        }
    }
}

/// The channel mask of `channels` channels when only the count is known
/// ([`Layout::for_count`]); 0 outside 1 to 6.
pub fn count_mask(channels: u16) -> u32 {
    Layout::for_count(channels).map_or(0, Layout::wav_mask)
}

/// The DSF channel type of `channels` channels when only the count is known: that of
/// [`Layout::for_count`], and 7 for any other count.
pub fn count_dsf_type(channels: u16) -> u32 {
    Layout::for_count(channels).map_or(7, Layout::dsf_type)
}

/// The mask of DSF channel type `channel_type` for a file of `channels` channels, or `None`
/// if the type is unknown or has another number of channels.
pub fn mask_for_dsf_type(channel_type: u32, channels: u16) -> Option<u32> {
    Layout::from_dsf_type(channel_type)
        .filter(|l| l.channels() == channels)
        .map(Layout::wav_mask)
}

/// The DSF channel type for a channel mask and count: the type with exactly that mask, or
/// [`count_dsf_type`] when no layout has it or it does not match the count.
pub fn dsf_type_for_mask(mask: u32, channels: u16) -> u32 {
    match Layout::from_wav_mask(mask) {
        Some(l) if l.channels() == channels => l.dsf_type(),
        _ => count_dsf_type(channels),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        for (i, l) in LAYOUTS.iter().enumerate() {
            assert_eq!(l.dsf_type(), i as u32 + 1);
            assert_eq!(Layout::from_dsf_type(l.dsf_type()), Some(*l));
            assert_eq!(Layout::from_wav_mask(l.wav_mask()), Some(*l));
            assert_eq!(
                mask_for_dsf_type(l.dsf_type(), l.channels()),
                Some(l.wav_mask())
            );
            assert_eq!(dsf_type_for_mask(l.wav_mask(), l.channels()), l.dsf_type());
        }
        assert_eq!(Layout::from_dsf_type(0), None);
        assert_eq!(Layout::from_dsf_type(8), None);
        // Four channels: two layouts, quad by count.
        assert_eq!(count_dsf_type(4), 4);
        assert_eq!(Layout::FrontLfe.channels(), 4);
        assert_eq!(dsf_type_for_mask(0x0F, 4), 5);
        // Six channels or fewer have a count default; others fall to 7 and mask 0.
        assert_eq!(count_mask(7), 0);
        assert_eq!(count_dsf_type(7), 7);
    }
}
