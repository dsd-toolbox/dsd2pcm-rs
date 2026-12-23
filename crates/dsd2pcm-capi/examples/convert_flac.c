/* Converts a DSF or DFF file to a 24-bit FLAC file at 176.4 kHz. FLAC output is a build
 * option of the library (feature flac-encode): without it the call returns
 * DSD2PCM_E_NOT_BUILT, and this program exits with status 3.
 * Usage: convert_flac IN.dsf OUT.flac */
#include <stdio.h>

#include "dsd2pcm.h"

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: convert_flac IN.dsf OUT.flac\n");
        return 2;
    }
    dsd2pcm_file_options opts = DSD2PCM_FILE_OPTIONS_INIT;
    opts.rate_hz = 176400;
    opts.output_format = DSD2PCM_OUTPUT_FLAC;
    dsd2pcm_file_report report = DSD2PCM_FILE_REPORT_INIT;
    int rc = dsd2pcm_convert_file(argv[1], argv[2], &opts, &report);
    if (rc == DSD2PCM_E_NOT_BUILT) {
        fprintf(stderr, "dsd2pcm: %s\n", dsd2pcm_last_error());
        return 3;
    }
    if (rc != DSD2PCM_OK) {
        fprintf(stderr, "dsd2pcm: %s\n", dsd2pcm_last_error());
        return 1;
    }
    printf("%.2f s, %llu samples per channel written as FLAC\n", report.seconds,
           (unsigned long long)report.out_samples);
    return 0;
}
