//! Matrix inversion using Gaussian elimination.

use crate::error::NetworkError;
use crate::linalg::matrix::Matrix;
use crate::linalg::solve::gauss_jordan_in_place;

/// Invert a square matrix with one Gauss-Jordan elimination over `[A | I]`.
///
/// Peak memory, in `f64` values: the caller's `matrix` (`n²`), the augmented matrix (`2n²`) and the
/// result (`n²`), the same peak as the per-column version it replaced (matrix, inverse, a clone of
/// the matrix and the augmented matrix).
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

    let mut augmented = Matrix::zeros(n, 2 * n);
    for row in 0..n {
        augmented.row_mut(row)[..n].copy_from_slice(matrix.row(row));
        augmented[(row, n + row)] = 1.0;
    }

    gauss_jordan_in_place(&mut augmented, n)?;

    let mut inverse = Matrix::zeros(n, n);
    for row in 0..n {
        inverse
            .row_mut(row)
            .copy_from_slice(&augmented.row(row)[n..]);
    }

    Ok(inverse)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use labdessem_core::{
        ids::BusId,
        test_support::synthetic::{SyntheticDims, synthetic_system},
    };

    use super::invert_matrix;
    use crate::error::NetworkError;
    use crate::linalg::matrix::Matrix;
    use crate::linalg::reference::{assert_bits_eq, invert_per_column};
    use crate::linalg::solve::ELIMINATION_UPDATES;
    use crate::topology::build_reduced_susceptance;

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

    fn assert_matches_per_column_reference(matrix: &Matrix) {
        assert_bits_eq(
            &invert_matrix(matrix).unwrap(),
            &invert_per_column(matrix).unwrap(),
        );
    }

    #[test]
    fn invert_matrix_matches_per_column_reference_bits() {
        for (buses, branches) in [(24, 38), (60, 100)] {
            let dims = SyntheticDims {
                buses,
                branches,
                thermals: 4,
                hydros: 2,
                submarkets: 2,
                periods: 2,
                line_capacity_factor: 4.0,
            };
            for seed in 1..=3 {
                let system = synthetic_system(seed, &dims);
                let positions: HashMap<BusId, usize> = system
                    .buses
                    .iter()
                    .filter(|bus| !bus.angle_reference)
                    .enumerate()
                    .map(|(position, bus)| (bus.id, position))
                    .collect();
                assert_matches_per_column_reference(&build_reduced_susceptance(
                    &system, &positions,
                ));
            }
        }

        let hand_made = [
            // zero diagonal: every pivot comes from a row swap
            vec![
                vec![0.0, 2.0, 1.0, 0.5],
                vec![3.0, 0.0, 1.0, 1.0],
                vec![1.0, 1.0, 0.0, 4.0],
                vec![2.0, 0.5, 3.0, 0.0],
            ],
            // 0.0 and 1e-13 below the factor threshold: those row updates are skipped
            vec![
                vec![2.0, 1e-13, 0.0, 1.0],
                vec![0.0, 3.0, 1e-13, 0.5],
                vec![1e-13, 0.0, 4.0, 1.0],
                vec![0.5, 0.0, 1e-13, 5.0],
            ],
            // equal pivot candidates in the first column: the strict comparison keeps the first
            vec![
                vec![0.7, 1.1, 0.3, 1.7],
                vec![-0.7, 2.9, 1.3, 0.1],
                vec![0.3, 0.9, 4.1, 2.3],
                vec![0.1, 0.5, 1.9, 6.7],
            ],
            // both at once
            vec![
                vec![0.0, 1e-13, 2.0, 0.0],
                vec![3.0, 0.0, 1e-13, 1.0],
                vec![0.0, 4.0, 0.0, 1e-13],
                vec![1e-13, 0.5, 1.0, 5.0],
            ],
        ];
        for rows in hand_made {
            assert_matches_per_column_reference(&Matrix::from_rows(&rows).unwrap());
        }

        let singular = Matrix::from_rows(&[
            vec![1.0, 2.0, 3.0],
            vec![2.0, 4.0, 6.0],
            vec![1.0, 0.0, 1.0],
        ])
        .unwrap();
        assert!(matches!(
            invert_matrix(&singular),
            Err(NetworkError::SingularMatrix)
        ));
        assert!(matches!(
            invert_per_column(&singular),
            Err(NetworkError::SingularMatrix)
        ));
    }

    #[test]
    fn invert_work_matches_single_elimination_count() {
        for (n, expected) in [(8_u64, 700), (32, 48112)] {
            let mut matrix = Matrix::zeros(n as usize, n as usize);
            for i in 0..n as usize {
                for j in 0..n as usize {
                    matrix[(i, j)] = 1.0 / (1 + i + j) as f64;
                }
                matrix[(i, i)] += n as f64;
            }

            ELIMINATION_UPDATES.with(|updates| updates.set(0));
            invert_matrix(&matrix).unwrap();
            let updates = ELIMINATION_UPDATES.with(Cell::get);

            assert_eq!(updates, expected, "n = {n}");
            assert_eq!(updates, (n - 1) * (3 * n * n + n) / 2, "n = {n}");
        }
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
