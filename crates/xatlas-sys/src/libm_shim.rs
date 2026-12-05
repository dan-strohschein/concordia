//! The functions `shim/xatlas_libm.h` routes xatlas's platform-dependent calls to.

use std::os::raw::{c_int, c_void};

/// `sinf` through Rust `libm`.
#[unsafe(no_mangle)]
pub extern "C" fn cm_xa_sinf(x: f32) -> f32 {
    libm::sinf(x)
}

/// `cosf` through Rust `libm`.
#[unsafe(no_mangle)]
pub extern "C" fn cm_xa_cosf(x: f32) -> f32 {
    libm::cosf(x)
}

/// `acosf` through Rust `libm`.
#[unsafe(no_mangle)]
pub extern "C" fn cm_xa_acosf(x: f32) -> f32 {
    libm::acosf(x)
}

/// `atan2f` through Rust `libm`.
#[unsafe(no_mangle)]
pub extern "C" fn cm_xa_atan2f(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

/// A C comparator.
type Compare = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;

/// `qsort` as a fixed stable merge sort: the right element goes first only if
/// `cmp(left, right) > 0`, so a comparator that never returns < 0 still sorts.
///
/// # Safety
/// `base` points at `count` elements of `size` bytes and `cmp` reads two of them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cm_xa_qsort(base: *mut c_void, count: usize, size: usize, cmp: Compare) {
    if count < 2 || size == 0 || base.is_null() {
        return;
    }
    // SAFETY: the caller passes `count * size` valid bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut(base.cast::<u8>(), count * size) };
    let mut order: Vec<usize> = (0..count).collect();
    let mut scratch = order.clone();
    let at = |i: usize| bytes[i * size..].as_ptr().cast::<c_void>();
    // SAFETY: both pointers are elements of the caller's array.
    let after = |a: usize, b: usize| unsafe { cmp(at(a), at(b)) } > 0;
    merge_sort(&mut order, &mut scratch, &after);
    let sorted: Vec<u8> = order
        .iter()
        .flat_map(|&i| bytes[i * size..(i + 1) * size].to_vec())
        .collect();
    bytes.copy_from_slice(&sorted);
}

/// Stable top-down merge sort of `order`, `after(a, b)` meaning `a` must follow `b`.
fn merge_sort(order: &mut [usize], scratch: &mut [usize], after: &dyn Fn(usize, usize) -> bool) {
    let n = order.len();
    if n < 2 {
        return;
    }
    let mid = n / 2;
    merge_sort(&mut order[..mid], &mut scratch[..mid], after);
    merge_sort(&mut order[mid..], &mut scratch[mid..], after);
    let (mut i, mut j) = (0, mid);
    for slot in scratch.iter_mut().take(n) {
        let take_right = j < n && (i >= mid || after(order[i], order[j]));
        *slot = if take_right {
            j += 1;
            order[j - 1]
        } else {
            i += 1;
            order[i - 1]
        };
    }
    order.copy_from_slice(&scratch[..n]);
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn broken_less(a: *const c_void, b: *const c_void) -> c_int {
        // SAFETY: the test passes u32 elements.
        let (a, b) = unsafe { (*a.cast::<u32>(), *b.cast::<u32>()) };
        c_int::from(b < a)
    }

    #[test]
    fn qsort_sorts_with_a_comparator_that_never_returns_negative() {
        let mut v: Vec<u32> = vec![9, 3, 7, 1, 8, 2, 2, 0, 5];
        // SAFETY: v is a u32 array of its length.
        unsafe { cm_xa_qsort(v.as_mut_ptr().cast(), v.len(), 4, broken_less) };
        assert_eq!(v, [0, 1, 2, 2, 3, 5, 7, 8, 9]);
    }
}
