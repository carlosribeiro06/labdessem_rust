//! Matrix multiplication.

use crate::error::NetworkError;
use crate::linalg::matrix::Matrix;

/// Multiply two matrices.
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
        let left_row = left.row(row_idx);
        for column_idx in 0..right.cols() {
            let mut value = 0.0;
            for k in 0..left.cols() {
                value += left_row[k] * right[(k, column_idx)];
            }
            product[(row_idx, column_idx)] = value;
        }
    }

    Ok(product)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::multiply_matrices;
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
