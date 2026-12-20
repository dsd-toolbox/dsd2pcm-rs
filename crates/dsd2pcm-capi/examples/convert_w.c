/* Windows only: converts a DSF or DFF file to a 24-bit WAV file at 176.4 kHz with
 * dsd2pcm_convert_file_w, so the paths may hold characters outside the ANSI code page.
 * Build: cl convert_w.c /I include dsd2pcm.dll.lib  (or gcc ... -ldsd2pcm in MinGW-w64)
 * Usage: convert_w IN.dsf OUT.wav (the paths as wide-character arguments) */
#ifndef _WIN32
#error "convert_w.c is for Windows: dsd2pcm_convert_file_w exists there only"
#endif
#include <stdio.h>
#include <wchar.h>

#include "dsd2pcm.h"

int wmain(int argc, wchar_t **argv) {
    if (argc != 3) {
        fwprintf(stderr, L"usage: convert_w IN.dsf OUT.wav\n");
        return 2;
    }
    dsd2pcm_file_options opts = DSD2PCM_FILE_OPTIONS_INIT;
    opts.rate_hz = 176400;
    dsd2pcm_file_report report = DSD2PCM_FILE_REPORT_INIT;
    int rc = dsd2pcm_convert_file_w(argv[1], argv[2], &opts, &report);
    if (rc != DSD2PCM_OK) {
        fprintf(stderr, "dsd2pcm: %s\n", dsd2pcm_last_error());
        return 1;
    }
    printf("%llu samples per channel\n", (unsigned long long)report.out_samples);
    return 0;
}
