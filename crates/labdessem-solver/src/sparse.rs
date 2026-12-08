//! Compressed sparse matrices with each entry at most once, for solvers that reject repeats.
//!
//! An [`LpTemplate`](crate::LpTemplate) or [`RowBatch`](crate::RowBatch) may list a (row, column)
//! pair more than once, and the model builds such matrices (every unit-commitment model of
//! `examples/24Barras` repeats 2752 pairs). The coefficients of a repeated pair add up: `good_lp`
//! sums them for `HiGHS`. CPLEX does not accept a repeated pair, so its backend passes the matrix
//! through [`MergeBuffers::merge`] first.

/// Grow-only buffers of [`MergeBuffers::merge`], so merging a matrix no larger than an earlier one
/// does not allocate.
#[derive(Default)]
pub(crate) struct MergeBuffers {
    starts: Vec<i32>,
    indices: Vec<i32>,
    values: Vec<f64>,
    /// For each minor index, the stamp of the major slot that last wrote it; 0 for none.
    seen: Vec<u64>,
    /// For each minor index, where its entry of the stamped slot sits in `indices`/`values`.
    position: Vec<usize>,
    /// Stamps of earlier slots, across calls, are at most this; so `seen` is never cleared, and a
    /// call costs time in its entries, not in `minor_count`.
    last_stamp: u64,
}

impl MergeBuffers {
    /// Rewrites the compressed sparse matrix `starts`/`indices`/`values` with each index at most
    /// once per major slot. In CSC form a slot is a column and an index a row; in CSR form the
    /// reverse. Repeated entries of a slot are summed in their order and keep the place of the
    /// first one; an entry whose value ends at exactly zero is dropped, since it adds nothing.
    ///
    /// `minor_count` bounds the indices. Returns the merged starts, indices and values. Takes time
    /// in the number of entries and slots, not in `minor_count`.
    ///
    /// # Errors
    ///
    /// When the starts are not monotone from 0 within `indices`, `values` and `indices` differ in
    /// length, or an index is negative or not below `minor_count`.
    pub(crate) fn merge(
        &mut self,
        starts: &[i32],
        indices: &[i32],
        values: &[f64],
        minor_count: usize,
    ) -> Result<(&[i32], &[i32], &[f64]), String> {
        if indices.len() != values.len() {
            return Err(format!(
                "{} indices but {} values",
                indices.len(),
                values.len()
            ));
        }
        let majors = starts.len().saturating_sub(1);
        grow(&mut self.starts, starts.len());
        grow(&mut self.indices, indices.len());
        grow(&mut self.values, values.len());
        grow(&mut self.seen, minor_count);
        grow(&mut self.position, minor_count);
        let slots = u64::try_from(majors).map_err(|e| e.to_string())?;
        if self.last_stamp.checked_add(slots).is_none() {
            self.seen.fill(0);
            self.last_stamp = 0;
        }
        let mut stamp = self.last_stamp;
        self.last_stamp += slots;

        let mut len = 0;
        let mut previous_end = 0;
        if let Some(first) = self.starts.first_mut() {
            *first = 0;
        }
        for major in 0..majors {
            let begin = usize::try_from(starts[major]).ok();
            let end = usize::try_from(starts[major + 1]).ok();
            let (Some(begin), Some(end)) = (begin, end) else {
                return Err(format!("negative start at slot {major}"));
            };
            if begin != previous_end || end < begin || end > indices.len() {
                return Err(format!(
                    "starts {begin}..{end} of slot {major} do not follow {previous_end} within {} entries",
                    indices.len()
                ));
            }
            previous_end = end;

            stamp += 1;
            let slot_begin = len;
            for k in begin..end {
                let index = indices[k];
                let minor = usize::try_from(index)
                    .ok()
                    .filter(|&minor| minor < minor_count)
                    .ok_or_else(|| {
                        format!("index {index} of slot {major} is not below {minor_count}")
                    })?;
                if self.seen[minor] == stamp {
                    self.values[self.position[minor]] += values[k];
                } else {
                    self.seen[minor] = stamp;
                    self.position[minor] = len;
                    self.indices[len] = index;
                    self.values[len] = values[k];
                    len += 1;
                }
            }
            let mut kept = slot_begin;
            for read in slot_begin..len {
                if self.values[read] != 0.0 {
                    self.indices[kept] = self.indices[read];
                    self.values[kept] = self.values[read];
                    kept += 1;
                }
            }
            len = kept;
            // `len` never exceeds `end`, a start that fit in an `i32`.
            self.starts[major + 1] = i32::try_from(len).map_err(|e| e.to_string())?;
        }
        if previous_end != indices.len() {
            return Err(format!(
                "the last start is {previous_end}, not the {} entries",
                indices.len()
            ));
        }
        Ok((
            &self.starts[..starts.len()],
            &self.indices[..len],
            &self.values[..len],
        ))
    }
}

/// Grows `buffer` to at least `len` entries; it never shrinks.
fn grow<T: Copy + Default>(buffer: &mut Vec<T>, len: usize) {
    if buffer.len() < len {
        buffer.resize(len, T::default());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::float_cmp)]

    use super::MergeBuffers;

    fn merged(
        buffers: &mut MergeBuffers,
        starts: &[i32],
        indices: &[i32],
        values: &[f64],
        minor_count: usize,
    ) -> (Vec<i32>, Vec<i32>, Vec<f64>) {
        let (s, i, v) = buffers
            .merge(starts, indices, values, minor_count)
            .expect("valid matrix");
        (s.to_vec(), i.to_vec(), v.to_vec())
    }

    #[test]
    fn a_matrix_without_repeats_is_unchanged() {
        let mut buffers = MergeBuffers::default();
        let got = merged(
            &mut buffers,
            &[0, 2, 2, 3],
            &[1, 0, 2],
            &[1.5, -2.0, 4.0],
            3,
        );
        assert_eq!(got, (vec![0, 2, 2, 3], vec![1, 0, 2], vec![1.5, -2.0, 4.0]));
    }

    #[test]
    fn repeated_entries_are_summed_in_order_at_the_first_place() {
        let mut buffers = MergeBuffers::default();
        let got = merged(
            &mut buffers,
            &[0, 4],
            &[1, 0, 1, 1],
            &[1.0, 2.0, 3.0, 0.5],
            2,
        );
        assert_eq!(got, (vec![0, 2], vec![1, 0], vec![4.5, 2.0]));
    }

    #[test]
    fn entries_that_sum_to_zero_and_explicit_zeros_are_dropped() {
        let mut buffers = MergeBuffers::default();
        let got = merged(
            &mut buffers,
            &[0, 3, 4],
            &[0, 1, 0, 2],
            &[2.0, 0.0, -2.0, 7.0],
            3,
        );
        assert_eq!(got, (vec![0, 0, 1], vec![2], vec![7.0]));
    }

    #[test]
    fn a_dropped_entry_does_not_capture_a_later_slot() {
        // Slot 0 writes index 1 at position 1 and then drops it; slot 1 starts at position 1 and
        // must not mistake its own index 1 for slot 0's.
        let mut buffers = MergeBuffers::default();
        let got = merged(
            &mut buffers,
            &[0, 3, 4],
            &[0, 1, 1, 1],
            &[1.0, 2.0, -2.0, 5.0],
            2,
        );
        assert_eq!(got, (vec![0, 1, 2], vec![0, 1], vec![1.0, 5.0]));
    }

    #[test]
    fn a_second_merge_does_not_see_the_first() {
        let mut buffers = MergeBuffers::default();
        merged(&mut buffers, &[0, 2], &[0, 0], &[1.0, 1.0], 1);
        let got = merged(&mut buffers, &[0, 1], &[0], &[3.0], 1);
        assert_eq!(got, (vec![0, 1], vec![0], vec![3.0]));
    }

    #[test]
    fn stamps_start_over_before_they_overflow() {
        let mut buffers = MergeBuffers::default();
        merged(&mut buffers, &[0, 1], &[0], &[1.0], 2);
        buffers.last_stamp = u64::MAX - 1;
        let got = merged(
            &mut buffers,
            &[0, 2, 4],
            &[1, 1, 0, 0],
            &[1.0, 2.0, 3.0, 4.0],
            2,
        );
        assert_eq!(got, (vec![0, 1, 2], vec![1, 0], vec![3.0, 7.0]));
        assert_eq!(buffers.last_stamp, 2);
    }

    #[test]
    fn malformed_input_is_an_error() {
        let mut buffers = MergeBuffers::default();
        assert!(buffers.merge(&[0, 1], &[2], &[1.0], 2).is_err());
        assert!(buffers.merge(&[0, 1], &[-1], &[1.0], 2).is_err());
        assert!(buffers.merge(&[0, 2], &[0], &[1.0], 2).is_err());
        assert!(buffers.merge(&[1, 1], &[0], &[1.0], 2).is_err());
        assert!(buffers.merge(&[0, 1], &[0, 1], &[1.0], 2).is_err());
        assert!(buffers.merge(&[0, 1, 0], &[0], &[1.0], 2).is_err());
    }
}
