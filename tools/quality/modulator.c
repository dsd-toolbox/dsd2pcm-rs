/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* The loop of ModulatorN.process in modulator.py, for `gen_signals.py --cc`: the same
 * operations on doubles in the same order, so the same bits. Build with -ffp-contract=off.
 * Returns -1, or the first sample at which the loop is unstable. */
long long modulate(int taps, const double *c, const double *d, double *e, double *r,
                   double limit, const double *x, unsigned char *out, long long n) {
    for (long long i = 0; i < n; i++) {
        double acc = 0.0;
        for (int k = 0; k < taps; k++) acc += c[k] * e[k] - d[k] * r[k];
        double u = x[i] + acc;
        double v = u >= 0.0 ? 1.0 : -1.0;
        out[i] = u >= 0.0;
        if (u > limit || u < -limit) return i;
        for (int k = taps - 1; k > 0; k--) {
            e[k] = e[k - 1];
            r[k] = r[k - 1];
        }
        e[0] = v - u;
        r[0] = acc;
    }
    return -1;
}
