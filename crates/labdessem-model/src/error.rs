//! Errors raised while building the optimization model.

use crate::row_layout::RowFamily;

/// Errors raised while building the optimization model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    /// Max swallowing is enabled but no bound is stored for this plant and period.
    #[error("missing max swallowing bound for plant {plant} period {period}")]
    MissingMaxSwallowingBound {
        /// Hydro plant name.
        plant: String,
        /// Internal 0-based model period.
        period: usize,
    },
    /// The rows of one family are split in more than one block.
    #[error("rows of family {family:?} are not contiguous")]
    RowFamilyNotContiguous {
        /// The family found in more than one block.
        family: RowFamily,
    },
    /// A row is not where the layout of its family puts it.
    #[error("row {row} of family {family:?} is out of place")]
    RowLayoutMismatch {
        /// Family of the misplaced row.
        family: RowFamily,
        /// Index of the row in the constraint set.
        row: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::ModelError;
    use crate::row_layout::RowFamily;

    #[test]
    fn missing_max_swallowing_bound_display_names_plant_and_period() {
        let err = ModelError::MissingMaxSwallowingBound {
            plant: "UHE-1".into(),
            period: 3,
        };

        assert_eq!(
            err.to_string(),
            "missing max swallowing bound for plant UHE-1 period 3"
        );
        assert!(std::error::Error::source(&err).is_none());
    }

    #[test]
    fn row_layout_errors_display_family_and_position() {
        let split = ModelError::RowFamilyNotContiguous {
            family: RowFamily::HydroBalance,
        };
        let misplaced = ModelError::RowLayoutMismatch {
            family: RowFamily::FlowCut,
            row: 42,
        };

        assert_eq!(
            split.to_string(),
            "rows of family HydroBalance are not contiguous"
        );
        assert_eq!(
            misplaced.to_string(),
            "row 42 of family FlowCut is out of place"
        );
    }
}
