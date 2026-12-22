//! Dense row-major matrix.

use std::ops::{Index, IndexMut};

use crate::error::NetworkError;

/// Dense `rows × cols` matrix of `f64` stored row-major in one `Vec`: element `(i, j)` is
/// `data[i * cols + j]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    rows: usize,
    cols: usize,
    data: Vec<f64>,
}

impl Matrix {
    /// A `rows × cols` matrix of zeros.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    /// Builds a matrix from rows of equal length; an empty slice gives a `0 × 0` matrix.
    ///
    /// # Errors
    ///
    /// Returns `NetworkError::DimensionMismatch` if the rows have different lengths.
    pub fn from_rows(rows: &[Vec<f64>]) -> Result<Self, NetworkError> {
        let cols = rows.first().map_or(0, Vec::len);
        if rows.iter().any(|row| row.len() != cols) {
            return Err(NetworkError::DimensionMismatch(
                "rows must have the same length".into(),
            ));
        }

        let mut data = Vec::with_capacity(rows.len() * cols);
        for row in rows {
            data.extend_from_slice(row);
        }
        Ok(Self {
            rows: rows.len(),
            cols,
            data,
        })
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn row(&self, i: usize) -> &[f64] {
        &self.data[i * self.cols..(i + 1) * self.cols]
    }

    pub fn row_mut(&mut self, i: usize) -> &mut [f64] {
        &mut self.data[i * self.cols..(i + 1) * self.cols]
    }

    pub(crate) fn swap_rows(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        let (head, tail) = self.data.split_at_mut(high * self.cols);
        head[low * self.cols..(low + 1) * self.cols].swap_with_slice(&mut tail[..self.cols]);
    }

    fn offset(&self, (i, j): (usize, usize)) -> usize {
        debug_assert!(i < self.rows && j < self.cols, "matrix index out of range");
        i * self.cols + j
    }
}

impl Index<(usize, usize)> for Matrix {
    type Output = f64;

    fn index(&self, index: (usize, usize)) -> &f64 {
        &self.data[self.offset(index)]
    }
}

impl IndexMut<(usize, usize)> for Matrix {
    fn index_mut(&mut self, index: (usize, usize)) -> &mut f64 {
        let offset = self.offset(index);
        &mut self.data[offset]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::Matrix;
    use crate::error::NetworkError;

    #[test]
    fn matrix_zeros_has_requested_shape_and_zero_elements() {
        let matrix = Matrix::zeros(2, 3);
        assert_eq!((matrix.rows(), matrix.cols()), (2, 3));
        assert!(matrix.row(0).iter().chain(matrix.row(1)).all(|&v| v == 0.0));
    }

    #[test]
    fn matrix_from_rows_stores_row_major() {
        let matrix = Matrix::from_rows(&[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]).unwrap();
        assert_eq!((matrix.rows(), matrix.cols()), (2, 3));
        assert_eq!(matrix.row(0), [1.0, 2.0, 3.0]);
        assert_eq!(matrix.row(1), [4.0, 5.0, 6.0]);
        assert_eq!(matrix[(0, 2)], 3.0);
        assert_eq!(matrix[(1, 0)], 4.0);
    }

    #[test]
    fn matrix_from_rows_of_nothing_is_zero_by_zero() {
        let matrix = Matrix::from_rows(&[]).unwrap();
        assert_eq!(matrix, Matrix::zeros(0, 0));
    }

    #[test]
    fn matrix_from_rows_keeps_rows_without_columns() {
        let matrix = Matrix::from_rows(&[vec![], vec![]]).unwrap();
        assert_eq!((matrix.rows(), matrix.cols()), (2, 0));
    }

    #[test]
    fn matrix_from_rows_rejects_ragged_rows() {
        let result = Matrix::from_rows(&[vec![1.0, 2.0], vec![3.0]]);
        assert!(matches!(result, Err(NetworkError::DimensionMismatch(_))));
    }

    #[test]
    fn matrix_index_mut_and_row_mut_write_in_place() {
        let mut matrix = Matrix::zeros(2, 2);
        matrix[(0, 1)] = 7.0;
        matrix.row_mut(1)[0] = 9.0;
        assert_eq!(matrix.row(0), [0.0, 7.0]);
        assert_eq!(matrix.row(1), [9.0, 0.0]);
    }

    #[test]
    fn matrix_swap_rows_exchanges_whole_rows_in_either_order() {
        let rows = [vec![1.0, 2.0], vec![3.0, 4.0], vec![5.0, 6.0]];
        let mut matrix = Matrix::from_rows(&rows).unwrap();

        matrix.swap_rows(0, 2);
        assert_eq!(matrix.row(0), [5.0, 6.0]);
        assert_eq!(matrix.row(1), [3.0, 4.0]);
        assert_eq!(matrix.row(2), [1.0, 2.0]);

        matrix.swap_rows(1, 0);
        assert_eq!(matrix.row(0), [3.0, 4.0]);
        assert_eq!(matrix.row(1), [5.0, 6.0]);
        assert_eq!(matrix.row(2), [1.0, 2.0]);
    }

    #[test]
    fn matrix_swap_rows_of_the_same_row_is_a_no_op() {
        let rows = [vec![1.0, 2.0], vec![3.0, 4.0]];
        let mut matrix = Matrix::from_rows(&rows).unwrap();
        matrix.swap_rows(1, 1);
        assert_eq!(matrix, Matrix::from_rows(&rows).unwrap());
    }
}
