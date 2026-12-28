//! Test oracle for the dense linear algebra: the code that predates `Matrix`, copied literally
//! over `Vec<Vec<f64>>` (per-column inversion, dense i-j-k product). Later tickets compare
//! their algorithms against it bit by bit and must not change it.

use super::matrix::Matrix;
use crate::error::NetworkError;

#[allow(clippy::needless_pass_by_value)]
fn solve_linear_system(matrix: Vec<Vec<f64>>, rhs: Vec<f64>) -> Result<Vec<f64>, NetworkError> {
    let n = matrix.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    if rhs.len() != n {
        return Err(NetworkError::InconsistentDimensions);
    }

    let mut augmented = vec![vec![0.0; n + 1]; n];
    for row in 0..n {
        for col in 0..n {
            augmented[row][col] = matrix[row][col];
        }
        augmented[row][n] = rhs[row];
    }

    for pivot in 0..n {
        let mut best_row = pivot;
        let mut best_value = augmented[pivot][pivot].abs();
        #[allow(clippy::needless_range_loop)]
        for row in (pivot + 1)..n {
            let candidate = augmented[row][pivot].abs();
            if candidate > best_value {
                best_row = row;
                best_value = candidate;
            }
        }

        if best_value <= 1e-12 {
            return Err(NetworkError::SingularMatrix);
        }

        if best_row != pivot {
            augmented.swap(best_row, pivot);
        }

        let pivot_value = augmented[pivot][pivot];
        #[allow(clippy::needless_range_loop)]
        for col in pivot..=n {
            augmented[pivot][col] /= pivot_value;
        }

        for row in 0..n {
            if row == pivot {
                continue;
            }

            let factor = augmented[row][pivot];
            if factor.abs() <= 1e-12 {
                continue;
            }

            #[allow(clippy::needless_range_loop)]
            for col in pivot..=n {
                augmented[row][col] -= factor * augmented[pivot][col];
            }
        }
    }

    Ok((0..n).map(|row| augmented[row][n]).collect())
}

fn invert_matrix(matrix: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, NetworkError> {
    let n = matrix.len();
    if n == 0 {
        return Ok(Vec::new());
    }

    if matrix.iter().any(|row| row.len() != n) {
        return Err(NetworkError::NonSquareMatrix);
    }

    let mut inverse = vec![vec![0.0; n]; n];
    for column in 0..n {
        let mut rhs = vec![0.0; n];
        rhs[column] = 1.0;
        let solution = solve_linear_system(matrix.to_vec(), rhs)?;
        for row in 0..n {
            inverse[row][column] = solution[row];
        }
    }

    Ok(inverse)
}

fn multiply_matrices(left: &[Vec<f64>], right: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, NetworkError> {
    if left.is_empty() || right.is_empty() {
        return Ok(Vec::new());
    }

    let left_columns = left[0].len();
    let right_rows = right.len();
    let right_columns = right[0].len();

    if left.iter().any(|row| row.len() != left_columns)
        || right.iter().any(|row| row.len() != right_columns)
    {
        return Err(NetworkError::DimensionMismatch(
            "matrices must be rectangular".into(),
        ));
    }

    if left_columns != right_rows {
        return Err(NetworkError::DimensionMismatch(format!(
            "left is {}x{}, right is {}x{}",
            left.len(),
            left_columns,
            right_rows,
            right_columns
        )));
    }

    let mut product = vec![vec![0.0; right_columns]; left.len()];
    for (row_idx, left_row) in left.iter().enumerate() {
        for column_idx in 0..right_columns {
            let mut value = 0.0;
            for k in 0..left_columns {
                value += left_row[k] * right[k][column_idx];
            }
            product[row_idx][column_idx] = value;
        }
    }

    Ok(product)
}

fn to_rows(matrix: &Matrix) -> Vec<Vec<f64>> {
    (0..matrix.rows()).map(|i| matrix.row(i).to_vec()).collect()
}

pub(crate) fn invert_per_column(matrix: &Matrix) -> Result<Matrix, NetworkError> {
    Matrix::from_rows(&invert_matrix(&to_rows(matrix))?)
}

pub(crate) fn multiply_dense(left: &Matrix, right: &Matrix) -> Result<Matrix, NetworkError> {
    Matrix::from_rows(&multiply_matrices(&to_rows(left), &to_rows(right))?)
}

/// Asserts equal dimensions and equal `to_bits()` for every element, naming the first
/// `(row, column)` that differs.
pub(crate) fn assert_bits_eq(actual: &Matrix, expected: &Matrix) {
    assert_eq!(
        (actual.rows(), actual.cols()),
        (expected.rows(), expected.cols()),
        "matrix dimensions differ"
    );
    for row in 0..actual.rows() {
        for col in 0..actual.cols() {
            let (a, e) = (actual[(row, col)], expected[(row, col)]);
            assert_eq!(
                a.to_bits(),
                e.to_bits(),
                "element ({row}, {col}) differs: {a:?} vs {e:?}"
            );
        }
    }
}
