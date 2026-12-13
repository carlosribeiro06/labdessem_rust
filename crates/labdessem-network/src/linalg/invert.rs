//! Matrix inversion using Gaussian elimination.

use crate::error::NetworkError;
use crate::linalg::matrix::Matrix;
use crate::linalg::solve::solve_linear_system;

/// Invert a square matrix using Gaussian elimination.
///
/// # Errors
///
/// Returns `NetworkError::NonSquareMatrix` if the matrix is not square.
/// Returns `NetworkError::SingularMatrix` if the matrix is singular.
pub fn invert_matrix(matrix: &Matrix) -> Result<Matrix, NetworkError> {
    let n = matrix.rows();
    if n == 0 {
        return Ok(Matrix::zeros(0, 0));
    }

    if matrix.cols() != n {
        return Err(NetworkError::NonSquareMatrix);
    }

    let mut inverse = Matrix::zeros(n, n);
    for column in 0..n {
        let mut rhs = vec![0.0; n];
        rhs[column] = 1.0;
        let solution = solve_linear_system(matrix, &rhs)?;
        for row in 0..n {
            inverse[(row, column)] = solution[row];
        }
    }

    Ok(inverse)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::invert_matrix;
    use crate::error::NetworkError;
    use crate::linalg::matrix::Matrix;
    use crate::linalg::reference::{assert_bits_eq, invert_per_column};

    #[test]
    fn invert_matrix_matches_reference_bits_on_dense_matrix() {
        let n = 10;
        let mut matrix = Matrix::zeros(n, n);
        for i in 0..n {
            for j in 0..n {
                matrix[(i, j)] = ((i * 7 + j * 13 + 3) % 11) as f64 / 7.0 - 0.6;
            }
            matrix[(i, i)] += 3.0;
        }
        assert_bits_eq(
            &invert_matrix(&matrix).unwrap(),
            &invert_per_column(&matrix).unwrap(),
        );
    }

    #[test]
    fn test_invert_identity_returns_identity() {
        let identity = Matrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0]]).unwrap();
        let inverse = invert_matrix(&identity).expect("should invert identity");

        assert!((inverse[(0, 0)] - 1.0).abs() < 1e-9);
        assert!((inverse[(0, 1)] - 0.0).abs() < 1e-9);
        assert!((inverse[(1, 0)] - 0.0).abs() < 1e-9);
        assert!((inverse[(1, 1)] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_invert_2x2_matrix() {
        let matrix = Matrix::from_rows(&[vec![4.0, 7.0], vec![2.0, 6.0]]).unwrap();
        let inverse = invert_matrix(&matrix).expect("should invert");

        assert!((inverse[(0, 0)] - 0.6).abs() < 1e-9);
        assert!((inverse[(0, 1)] - (-0.7)).abs() < 1e-9);
        assert!((inverse[(1, 0)] - (-0.2)).abs() < 1e-9);
        assert!((inverse[(1, 1)] - 0.4).abs() < 1e-9);
    }

    #[test]
    fn test_invert_singular_matrix_fails() {
        let singular = Matrix::from_rows(&[vec![1.0, 2.0], vec![2.0, 4.0]]).unwrap();
        assert!(invert_matrix(&singular).is_err());
    }

    #[test]
    fn test_invert_empty_matrix() {
        let empty = Matrix::from_rows(&[]).unwrap();
        let result = invert_matrix(&empty).expect("empty inversion should succeed");
        assert_eq!(result, Matrix::zeros(0, 0));
    }

    #[test]
    fn test_invert_non_square_matrix_fails() {
        let wide = Matrix::from_rows(&[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]).unwrap();
        assert!(matches!(
            invert_matrix(&wide),
            Err(NetworkError::NonSquareMatrix)
        ));
    }
}
