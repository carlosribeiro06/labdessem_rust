//! Linear system solver using Gaussian elimination.

use crate::error::NetworkError;
use crate::linalg::matrix::Matrix;

/// Solve a linear system Ax = b using Gaussian elimination with partial pivoting.
///
/// # Errors
///
/// Returns `NetworkError::NonSquareMatrix` if the matrix is not square.
/// Returns `NetworkError::InconsistentDimensions` if dimensions don't match.
/// Returns `NetworkError::SingularMatrix` if the matrix is singular.
pub fn solve_linear_system(matrix: &Matrix, rhs: &[f64]) -> Result<Vec<f64>, NetworkError> {
    let n = matrix.rows();
    if n == 0 {
        return Ok(Vec::new());
    }
    if matrix.cols() != n {
        return Err(NetworkError::NonSquareMatrix);
    }
    if rhs.len() != n {
        return Err(NetworkError::InconsistentDimensions);
    }

    let mut augmented = Matrix::zeros(n, n + 1);
    for row in 0..n {
        for col in 0..n {
            augmented[(row, col)] = matrix[(row, col)];
        }
        augmented[(row, n)] = rhs[row];
    }

    gauss_jordan_in_place(&mut augmented, n)?;

    Ok((0..n).map(|row| augmented[(row, n)]).collect())
}

#[cfg(test)]
thread_local! {
    pub(crate) static ELIMINATION_UPDATES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Gauss-Jordan elimination with partial pivoting on the `n × (n + k)` augmented matrix `[A | R]`.
///
/// The first `n` columns are `A`; the pivot, the row swaps and the factors depend only on them.
/// Every row operation covers the whole row from the pivot column on, so each of the `k` right-hand
/// sides gets exactly the operations of a separate elimination. On return `A` has become the
/// identity and `R` holds `A⁻¹ R`.
///
/// # Errors
///
/// Returns `NetworkError::SingularMatrix` if a pivot is not above `1e-12`.
pub(crate) fn gauss_jordan_in_place(aug: &mut Matrix, n: usize) -> Result<(), NetworkError> {
    debug_assert!(aug.rows() == n && aug.cols() >= n);
    let cols = aug.cols();

    for pivot in 0..n {
        let mut best_row = pivot;
        let mut best_value = aug[(pivot, pivot)].abs();
        for row in (pivot + 1)..n {
            let candidate = aug[(row, pivot)].abs();
            if candidate > best_value {
                best_row = row;
                best_value = candidate;
            }
        }

        if best_value <= 1e-12 {
            return Err(NetworkError::SingularMatrix);
        }

        if best_row != pivot {
            aug.swap_rows(best_row, pivot);
        }

        let pivot_value = aug[(pivot, pivot)];
        for col in pivot..cols {
            aug[(pivot, col)] /= pivot_value;
        }

        for row in 0..n {
            if row == pivot {
                continue;
            }

            let factor = aug[(row, pivot)];
            if factor.abs() <= 1e-12 {
                continue;
            }

            for col in pivot..cols {
                aug[(row, col)] -= factor * aug[(pivot, col)];
                #[cfg(test)]
                ELIMINATION_UPDATES.with(|updates| updates.set(updates.get() + 1));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::solve_linear_system;
    use crate::error::NetworkError;
    use crate::linalg::matrix::Matrix;

    #[test]
    fn test_solve_linear_system() {
        let matrix = Matrix::from_rows(&[vec![2.0, 1.0], vec![1.0, 3.0]]).unwrap();
        let rhs = [5.0, 5.0];
        let solution = solve_linear_system(&matrix, &rhs).expect("should solve");

        assert!((solution[0] - 2.0).abs() < 1e-9);
        assert!((solution[1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_solve_singular_fails() {
        let matrix = Matrix::from_rows(&[vec![1.0, 2.0], vec![2.0, 4.0]]).unwrap();
        let rhs = [3.0, 6.0];
        assert!(solve_linear_system(&matrix, &rhs).is_err());
    }

    #[test]
    fn test_solve_empty() {
        let matrix = Matrix::from_rows(&[]).unwrap();
        let result = solve_linear_system(&matrix, &[]).expect("empty should succeed");
        assert_eq!(result, [] as [f64; 0]);
    }

    #[test]
    fn solve_linear_system_rejects_non_square_matrix() {
        let wide = Matrix::from_rows(&[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]).unwrap();
        let result = solve_linear_system(&wide, &[1.0, 2.0]);
        assert!(matches!(result, Err(NetworkError::NonSquareMatrix)));

        let tall = Matrix::from_rows(&[vec![1.0], vec![2.0]]).unwrap();
        let result = solve_linear_system(&tall, &[1.0, 2.0]);
        assert!(matches!(result, Err(NetworkError::NonSquareMatrix)));
    }

    #[test]
    fn solve_linear_system_rejects_rhs_of_the_wrong_length() {
        let matrix = Matrix::from_rows(&[vec![2.0, 1.0], vec![1.0, 3.0]]).unwrap();
        let result = solve_linear_system(&matrix, &[1.0]);
        assert!(matches!(result, Err(NetworkError::InconsistentDimensions)));
    }
}
