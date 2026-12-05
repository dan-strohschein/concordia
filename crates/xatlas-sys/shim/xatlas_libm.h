// Concordia's forced include for the vendored, unmodified xatlas.cpp (`-include xatlas_libm.h`).
// It routes every platform-dependent library call to functions the Rust side exports, so the
// same input gives the same bits on every platform:
//  - sinf, cosf, acosf, atan2f: platform libms differ in the last bit; Rust `libm` does not.
//  - qsort: OpenNL's comparator never returns < 0, so the result depends on the libc's qsort
//    algorithm (glibc merge sort sorts it, introsort-style qsorts may not); ours is a fixed
//    stable merge sort taking the right element only when cmp(left, right) > 0.
//  - std::thread::hardware_concurrency: xatlas sizes its scheduler and thread-locals with it and
//    has no option for it; renamed so the wrapper sets the thread count per call.
// sqrtf, fabsf, fabs, floorf, ceilf, sqrt are IEEE-exact everywhere and are left alone.
#ifndef CONCORDIA_XATLAS_LIBM_H
#define CONCORDIA_XATLAS_LIBM_H

#define hardware_concurrency cm_xa_hardware_concurrency

#include <math.h>
#include <stdlib.h>

#ifdef __cplusplus
extern "C" {
#endif
float cm_xa_sinf(float x);
float cm_xa_cosf(float x);
float cm_xa_acosf(float x);
float cm_xa_atan2f(float y, float x);
void cm_xa_qsort(void *base, size_t count, size_t size, int (*cmp)(const void *, const void *));
#ifdef __cplusplus
}
#endif

// CM_XA_NATIVE_MATH / CM_XA_NATIVE_QSORT: spike-only switches to measure what each redirect changes.
#ifndef CM_XA_NATIVE_MATH
#define sinf cm_xa_sinf
#define cosf cm_xa_cosf
#define acosf cm_xa_acosf
#define atan2f cm_xa_atan2f
#endif
#ifndef CM_XA_NATIVE_QSORT
#define qsort cm_xa_qsort
#endif

#endif
