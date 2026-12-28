//! Matrix multiplication.

use crate::error::NetworkError;
use crate::linalg::matrix::Matrix;

#[cfg(test)]
thread_local! {
    pub(crate) static MULTIPLY_UPDATES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Multiply two matrices.
///
/// Row `i` of the product starts at `+0.0` and receives `left[(i, k)] * right[(k, j)]` for
/// increasing `k`; terms whose left operand is `0.0` or `-0.0` are skipped, so the work is
/// `nnz(left) * right.cols()` multiply-adds. The result has the same bits as the dense triple loop
/// when every element of `right` is finite: a skipped term `0 * inf` would be `NaN` there.
///
/// # Errors
///
/// Returns `NetworkError::DimensionMismatch` if the matrices have incompatible dimensions.
pub fn multiply_matrices(left: &Matrix, right: &Matrix) -> Result<Matrix, NetworkError> {
    if left.rows() == 0 || right.rows() == 0 {
        return Ok(Matrix::zeros(0, 0));
    }

    if left.cols() != right.rows() {
        return Err(NetworkError::DimensionMismatch(format!(
            "left is {}x{}, right is {}x{}",
            left.rows(),
            left.cols(),
            right.rows(),
            right.cols()
        )));
    }

    let mut product = Matrix::zeros(left.rows(), right.cols());
    for row_idx in 0..left.rows() {
        let product_row = product.row_mut(row_idx);
        for (k, &a) in left.row(row_idx).iter().enumerate() {
            if a == 0.0 {
                continue;
            }
            for (value, &b) in product_row.iter_mut().zip(right.row(k)) {
                *value += a * b;
                #[cfg(test)]
                MULTIPLY_UPDATES.with(|updates| updates.set(updates.get() + 1));
            }
        }
    }

    Ok(product)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::cell::Cell;

    use super::{MULTIPLY_UPDATES, multiply_matrices};
    use crate::error::NetworkError;
    use crate::linalg::matrix::Matrix;
    use crate::linalg::reference::{assert_bits_eq, multiply_dense};

    fn dense(rows: usize, cols: usize, salt: usize) -> Matrix {
        let mut matrix = Matrix::zeros(rows, cols);
        for i in 0..rows {
            for j in 0..cols {
                matrix[(i, j)] = ((i * 7 + j * 13 + salt) % 11) as f64 / 7.0 - 0.6;
            }
        }
        matrix
    }

    fn seeded(rows: usize, cols: usize, seed: u64) -> Matrix {
        let mut state = seed;
        let mut matrix = Matrix::zeros(rows, cols);
        for i in 0..rows {
            for j in 0..cols {
                state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^= z >> 31;
                matrix[(i, j)] = match z % 8 {
                    0 => -0.0,
                    1 => 0.0,
                    2 => 1e-14,
                    3 => -1e-14,
                    _ => ((z >> 8) % 2001) as f64 / 1000.0 - 1.0,
                };
            }
        }
        matrix
    }

    #[test]
    fn multiply_matrices_matches_dense_reference_bits() {
        for (m, n, p) in [(1, 1, 1), (5, 7, 4), (9, 12, 8), (3, 30, 25)] {
            for seed in 1..=20 {
                let left = seeded(m, n, seed);
                let right = seeded(n, p, 1000 + seed);
                assert_bits_eq(
                    &multiply_matrices(&left, &right).unwrap(),
                    &multiply_dense(&left, &right).unwrap(),
                );
            }
        }
    }

    #[test]
    fn multiply_work_counts_only_nonzero_left_entries() {
        let left = Matrix::from_rows(&[
            vec![1.0, 0.0, -2.0, 0.0],
            vec![0.0, 3.0, -0.0, 4.0],
            vec![0.5, 0.0, 0.0, 0.0],
        ])
        .unwrap();
        let right = seeded(4, 6, 7);

        MULTIPLY_UPDATES.with(|updates| updates.set(0));
        multiply_matrices(&left, &right).unwrap();

        // 5 non-zero entries times 6 columns; the dense product does 3 * 4 * 6 = 72
        assert_eq!(MULTIPLY_UPDATES.with(Cell::get), 30);
    }

    #[test]
    fn multiply_matrices_matches_reference_bits_on_dense_operands() {
        let left = dense(9, 12, 3);
        let right = dense(12, 8, 5);
        assert_bits_eq(
            &multiply_matrices(&left, &right).unwrap(),
            &multiply_dense(&left, &right).unwrap(),
        );
    }

    #[test]
    fn test_multiply_2x2_matrices() {
        let a = Matrix::from_rows(&[vec![1.0, 2.0], vec![3.0, 4.0]]).unwrap();
        let b = Matrix::from_rows(&[vec![5.0, 6.0], vec![7.0, 8.0]]).unwrap();
        let result = multiply_matrices(&a, &b).unwrap();
        let expected = Matrix::from_rows(&[vec![19.0, 22.0], vec![43.0, 50.0]]).unwrap();
        assert_eq!(result, expected);
    }

    #[test]
    fn test_multiply_identity() {
        let a = Matrix::from_rows(&[vec![1.0, 2.0], vec![3.0, 4.0]]).unwrap();
        let i = Matrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0]]).unwrap();
        let result = multiply_matrices(&a, &i).unwrap();
        assert_eq!(result, a);
    }

    #[test]
    fn test_multiply_non_square_operands() {
        let a = Matrix::from_rows(&[vec![1.0, 2.0, 3.0]]).unwrap(); // 1x3
        let b = Matrix::from_rows(&[vec![1.0], vec![2.0], vec![3.0]]).unwrap(); // 3x1
        let result = multiply_matrices(&a, &b).unwrap();
        assert_eq!(result, Matrix::from_rows(&[vec![14.0]]).unwrap());
    }

    #[test]
    fn test_multiply_dimension_mismatch() {
        let a = Matrix::from_rows(&[vec![1.0, 2.0, 3.0]]).unwrap(); // 1x3
        let b = Matrix::from_rows(&[vec![1.0, 2.0]]).unwrap(); // 1x2
        let result = multiply_matrices(&a, &b);
        assert!(matches!(
            result,
            Err(NetworkError::DimensionMismatch(message)) if message == "left is 1x3, right is 1x2"
        ));
    }

    #[test]
    fn test_multiply_empty() {
        let empty = Matrix::from_rows(&[]).unwrap();
        let result = multiply_matrices(&empty, &empty).unwrap();
        assert_eq!(result, Matrix::zeros(0, 0));
    }
}
