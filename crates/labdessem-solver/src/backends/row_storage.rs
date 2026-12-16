//! Row-wise copy of a CSC matrix, built once per load and extended by appended rows.

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(0) };
}

#[cfg(test)]
fn step() {
    STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// CSR view of the loaded CSC matrix. Buffers only grow, so the capacity survives successive loads.
#[derive(Default)]
pub(crate) struct RowStorage {
    row_starts: Vec<usize>,
    row_cols: Vec<usize>,
    row_vals: Vec<f64>,
    cursor: Vec<usize>,
    order: Vec<usize>,
}

impl RowStorage {
    /// Reserves what `load_from_csc` and `append_row` fill for a matrix of up to `rows` rows and
    /// `nnz` non-zeros, so that neither reallocates within that size. `order` holds the terms of one
    /// appended row, at most `nnz`.
    pub(crate) fn reserve(&mut self, rows: usize, nnz: usize) {
        self.row_starts.reserve(rows + 1);
        self.row_cols.reserve(nnz);
        self.row_vals.reserve(nnz);
        self.cursor.reserve(rows);
        self.order.reserve(nnz);
    }

    /// Non-zeros held: the loaded and the appended ones.
    pub(crate) fn nnz(&self) -> usize {
        self.row_cols.len()
    }

    /// Transposes a validated CSC matrix with a stable counting sort.
    ///
    /// Within a row, entries are ordered by column ascending and, inside a column, by `k`
    /// ascending: the order the row terms reach the solver, which is part of the result contract.
    pub(crate) fn load_from_csc(
        &mut self,
        num_rows: usize,
        col_starts: &[i32],
        row_indices: &[i32],
        values: &[f64],
    ) {
        self.row_starts.clear();
        self.row_starts.resize(num_rows + 1, 0);
        for bounds in col_starts.windows(2) {
            #[cfg(test)]
            step();
            for k in bounds[0] as usize..bounds[1] as usize {
                #[cfg(test)]
                step();
                self.row_starts[row_indices[k] as usize + 1] += 1;
            }
        }

        let mut total = 0;
        for start in &mut self.row_starts {
            #[cfg(test)]
            step();
            total += *start;
            *start = total;
        }

        self.cursor.clear();
        self.cursor.extend_from_slice(&self.row_starts[..num_rows]);

        self.row_cols.clear();
        self.row_cols.resize(values.len(), 0);
        self.row_vals.clear();
        self.row_vals.resize(values.len(), 0.0);
        for (col, bounds) in col_starts.windows(2).enumerate() {
            #[cfg(test)]
            step();
            for k in bounds[0] as usize..bounds[1] as usize {
                #[cfg(test)]
                step();
                let row = row_indices[k] as usize;
                let pos = self.cursor[row];
                self.row_cols[pos] = col;
                self.row_vals[pos] = values[k];
                self.cursor[row] = pos + 1;
            }
        }
    }

    /// Appends a row after the loaded ones, in `O(cols.len())` when `cols` is already ascending and
    /// `O(k log k)` otherwise. Needs a prior `load_from_csc`, which sizes `row_starts`.
    ///
    /// Terms are ordered by column ascending and, inside a column, by their position in `cols`: the
    /// order `load_from_csc` gives the same terms. `cols` must be non-negative (`RowBatch::validate`).
    pub(crate) fn append_row(&mut self, cols: &[i32], vals: &[f64]) {
        debug_assert!(
            !self.row_starts.is_empty(),
            "append_row before load_from_csc"
        );
        debug_assert_eq!(cols.len(), vals.len());
        #[cfg(test)]
        step();
        if cols.is_sorted() {
            for (&col, &val) in cols.iter().zip(vals) {
                #[cfg(test)]
                step();
                self.row_cols.push(col as usize);
                self.row_vals.push(val);
            }
        } else {
            self.order.clear();
            self.order.extend(0..cols.len());
            self.order.sort_unstable_by_key(|&j| (cols[j], j));
            for &j in &self.order {
                #[cfg(test)]
                step();
                self.row_cols.push(cols[j] as usize);
                self.row_vals.push(vals[j]);
            }
        }
        self.row_starts.push(self.row_cols.len());
    }

    pub(crate) fn row(&self, row: usize) -> (&[usize], &[f64]) {
        let range = self.row_starts[row]..self.row_starts[row + 1];
        (&self.row_cols[range.clone()], &self.row_vals[range])
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{RowStorage, STEPS};

    struct Csc {
        num_rows: usize,
        col_starts: Vec<i32>,
        row_indices: Vec<i32>,
        values: Vec<f64>,
    }

    fn index(value: usize) -> i32 {
        i32::try_from(value).expect("fixture index fits i32")
    }

    /// Column `c` has `c % 4` entries on rows `(stride * c + 5 * j) % num_rows`, repeats its first
    /// entry with another value when `c % 3 == 0`, and is empty when `c % 7 == 6`.
    fn formula_csc(num_rows: usize, num_cols: usize, stride: usize) -> Csc {
        let mut col_starts = vec![0];
        let mut row_indices = Vec::new();
        let mut values = Vec::new();
        for col in 0..num_cols {
            if num_rows > 0 && col % 7 != 6 {
                let count = col % 4;
                for j in 0..count {
                    row_indices.push(index((stride * col + 5 * j) % num_rows));
                    values.push(f64::from(index(row_indices.len())) / 7.0);
                }
                if col % 3 == 0 && count > 0 {
                    let first = row_indices[row_indices.len() - count];
                    row_indices.push(first);
                    values.push(f64::from(index(row_indices.len())) + 0.25);
                }
            }
            col_starts.push(index(row_indices.len()));
        }
        Csc {
            num_rows,
            col_starts,
            row_indices,
            values,
        }
    }

    fn load(storage: &mut RowStorage, csc: &Csc) {
        storage.load_from_csc(csc.num_rows, &csc.col_starts, &csc.row_indices, &csc.values);
    }

    /// The `O(rows * nnz)` scan that `build_and_solve` used before the transpose.
    fn reference_rows(csc: &Csc) -> Vec<Vec<(usize, u64)>> {
        let num_cols = csc.col_starts.len() - 1;
        (0..csc.num_rows)
            .map(|row| {
                let mut terms = Vec::new();
                for col in 0..num_cols {
                    for k in csc.col_starts[col] as usize..csc.col_starts[col + 1] as usize {
                        if csc.row_indices[k] as usize == row {
                            terms.push((col, csc.values[k].to_bits()));
                        }
                    }
                }
                terms
            })
            .collect()
    }

    #[test]
    fn row_assembly_matches_reference_transpose() {
        let cases = [(0, 5), (1, 12), (7, 30), (40, 30), (97, 100)];
        let mut storage = RowStorage::default();
        let mut saw_empty_row = false;
        let mut saw_empty_col = false;
        let mut saw_repeated_pair = false;
        for (num_rows, num_cols) in cases {
            let csc = formula_csc(num_rows, num_cols, 3);
            let expected = reference_rows(&csc);
            load(&mut storage, &csc);
            for (row, expected_terms) in expected.iter().enumerate() {
                let (cols, vals) = storage.row(row);
                let got: Vec<(usize, u64)> = cols
                    .iter()
                    .zip(vals)
                    .map(|(&col, value)| (col, value.to_bits()))
                    .collect();
                assert_eq!(
                    &got, expected_terms,
                    "case {num_rows}x{num_cols}, row {row}"
                );
                saw_empty_row |= got.is_empty();
                saw_repeated_pair |= got.windows(2).any(|pair| pair[0].0 == pair[1].0);
            }
            saw_empty_col |= csc
                .col_starts
                .windows(2)
                .any(|bounds| bounds[0] == bounds[1]);
        }
        assert!(
            saw_empty_row && saw_empty_col && saw_repeated_pair,
            "fixtures lost coverage"
        );
    }

    fn steps_to_load(num_rows: usize, num_cols: usize) -> u64 {
        let csc = formula_csc(num_rows, num_cols, 3);
        STEPS.with(|steps| steps.set(0));
        load(&mut RowStorage::default(), &csc);
        STEPS.with(std::cell::Cell::get)
    }

    #[test]
    fn row_transpose_work_is_linear() {
        // 84 = lcm(4, 3, 7): the column pattern repeats, so nnz scales exactly with the columns.
        let small = steps_to_load(100, 168);
        let large = steps_to_load(400, 672);
        assert!(small > 0);
        assert!(
            large * 2 <= small * 9,
            "steps(4n) = {large}, steps(n) = {small}"
        );
    }

    fn append_all(storage: &mut RowStorage, rows: &[(&[i32], &[f64])]) {
        for &(cols, vals) in rows {
            storage.append_row(cols, vals);
        }
    }

    fn steps_to_append(num_rows: usize) -> u64 {
        let mut storage = RowStorage::default();
        storage.load_from_csc(0, &[0], &[], &[]);
        let terms: Vec<(Vec<i32>, Vec<f64>)> = (0..num_rows)
            .map(|row| {
                let first = index(row % 7);
                (vec![first, first, first + 2], vec![1.0, 2.0, 3.0])
            })
            .collect();
        STEPS.with(|steps| steps.set(0));
        for (cols, vals) in &terms {
            storage.append_row(cols, vals);
        }
        STEPS.with(std::cell::Cell::get)
    }

    #[test]
    fn append_row_work_is_linear() {
        let small = steps_to_append(100);
        let large = steps_to_append(400);
        assert!(small > 0);
        assert!(
            large * 2 <= small * 9,
            "steps(4n) = {large}, steps(n) = {small}"
        );
    }

    fn rows_bits(storage: &RowStorage, num_rows: usize) -> Vec<Vec<(usize, u64)>> {
        (0..num_rows)
            .map(|row| {
                let (cols, vals) = storage.row(row);
                cols.iter()
                    .zip(vals)
                    .map(|(&col, value)| (col, value.to_bits()))
                    .collect()
            })
            .collect()
    }

    /// The CSC of `csc` plus `appended` as rows `csc.num_rows..`, each column listing the base
    /// entries first and then the appended terms in batch order.
    fn with_rows(csc: &Csc, appended: &[(&[i32], &[f64])]) -> Csc {
        let mut col_starts = vec![0];
        let mut row_indices = Vec::new();
        let mut values = Vec::new();
        for col in 0..csc.col_starts.len() - 1 {
            for k in csc.col_starts[col] as usize..csc.col_starts[col + 1] as usize {
                row_indices.push(csc.row_indices[k]);
                values.push(csc.values[k]);
            }
            for (i, &(cols, vals)) in appended.iter().enumerate() {
                for (&c, &value) in cols.iter().zip(vals) {
                    if c as usize == col {
                        row_indices.push(index(csc.num_rows + i));
                        values.push(value);
                    }
                }
            }
            col_starts.push(index(row_indices.len()));
        }
        Csc {
            num_rows: csc.num_rows + appended.len(),
            col_starts,
            row_indices,
            values,
        }
    }

    #[test]
    fn append_row_keeps_column_order_with_duplicates() {
        let base = formula_csc(7, 30, 3);
        let appended: [(&[i32], &[f64]); 4] = [
            (&[3, 1, 3, 0, 1], &[10.0, 11.0, 12.0, 13.0, 14.0]),
            (&[0, 0, 2], &[1.0, 2.0, 3.0]),
            (&[], &[]),
            (&[29, 5, 5], &[0.1, 0.2, 0.3]),
        ];

        let mut storage = RowStorage::default();
        load(&mut storage, &base);
        let before = rows_bits(&storage, base.num_rows);
        append_all(&mut storage, &appended);

        let (cols, vals) = storage.row(base.num_rows);
        assert_eq!(cols, [0, 1, 1, 3, 3]);
        assert_eq!(vals, [13.0, 11.0, 14.0, 10.0, 12.0]);
        let (cols, vals) = storage.row(base.num_rows + 3);
        assert_eq!(cols, [5, 5, 29]);
        assert_eq!(vals, [0.2, 0.3, 0.1]);

        let full = with_rows(&base, &appended);
        let mut reloaded = RowStorage::default();
        load(&mut reloaded, &full);
        assert_eq!(
            rows_bits(&storage, full.num_rows),
            rows_bits(&reloaded, full.num_rows),
            "appended rows differ from a load of the matrix that holds them"
        );
        assert_eq!(rows_bits(&storage, base.num_rows), before);
    }

    #[test]
    fn load_from_csc_reuses_capacity() {
        let capacities = |storage: &RowStorage| {
            [
                storage.row_starts.capacity(),
                storage.row_cols.capacity(),
                storage.row_vals.capacity(),
                storage.cursor.capacity(),
            ]
        };
        let mut storage = RowStorage::default();
        load(&mut storage, &formula_csc(40, 30, 3));
        let before = capacities(&storage);
        load(&mut storage, &formula_csc(40, 30, 11));
        assert_eq!(capacities(&storage), before);
    }

    #[test]
    fn reserve_keeps_capacity_for_load_and_append() {
        fn buffer<T>(buffer: &Vec<T>) -> (usize, usize) {
            (buffer.as_ptr().addr(), buffer.capacity())
        }
        let buffers = |storage: &RowStorage| {
            [
                buffer(&storage.row_starts),
                buffer(&storage.row_cols),
                buffer(&storage.row_vals),
                buffer(&storage.cursor),
                buffer(&storage.order),
            ]
        };
        let base = formula_csc(40, 30, 3);
        let appended: [(&[i32], &[f64]); 2] =
            [(&[3, 1, 3], &[1.0, 2.0, 3.0]), (&[0, 2], &[4.0, 5.0])];
        let rows = base.num_rows + appended.len();
        let nnz = base.values.len() + 5;

        let mut storage = RowStorage::default();
        storage.reserve(rows, nnz);
        let reserved = buffers(&storage);
        load(&mut storage, &base);
        append_all(&mut storage, &appended);

        assert_eq!(
            storage.nnz(),
            nnz,
            "the fixture did not fill the reservation"
        );
        assert_eq!(buffers(&storage), reserved);
    }
}
