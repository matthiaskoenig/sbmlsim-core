//! Independent consistency checks. XML reader diagnostics are unconditional.
use serde::{Deserialize, Serialize};

/// All passes are enabled by default. Missing fields inherit these defaults.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ValidationOptions {
    /// Enforce additional specification constraints beyond reference diagnostics.
    pub specification: bool,
    /// Retain more diagnostics for hosts that consume individual findings.
    pub extended_report: bool,
    pub internal_consistency: bool,
    pub general_consistency: bool,
    pub identifier_consistency: bool,
    pub mathml_consistency: bool,
    pub units_consistency: bool,
    pub sbo_consistency: bool,
    pub overdetermined_model: bool,
    pub modeling_practice: bool,
    pub comp_flat_model: bool,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self::full()
    }
}

impl ValidationOptions {
    /// Run all implemented passes. See the report for remaining coverage limits.
    pub const fn full() -> Self {
        Self {
            specification: false,
            extended_report: false,
            internal_consistency: true,
            general_consistency: true,
            identifier_consistency: true,
            mathml_consistency: true,
            units_consistency: true,
            sbo_consistency: true,
            overdetermined_model: true,
            modeling_practice: true,
            comp_flat_model: true,
        }
    }

    /// Include normative checks outside the default reference profile.
    pub const fn specification() -> Self {
        Self {
            specification: true,
            ..Self::full()
        }
    }

    /// Keep unit identifier resolution, but omit dimensional analysis.
    pub const fn fast() -> Self {
        Self {
            units_consistency: false,
            ..Self::full()
        }
    }

    // Some passes share an index or walk. Select diagnostics before they
    // affect downstream passes or consume any of the bounded report.
    // Codes describe the pass that runs the rule, not its catalog label.
    pub(super) fn enabled(self, code: u32) -> bool {
        match code {
            1010501 => self.units_consistency,
            10301..=10307 | 10313 => self.identifier_consistency,
            10208..=10219 | 10221 | 10223..=10225 => self.mathml_consistency,
            10601 => self.overdetermined_model,
            10701..=10719 | 99701..=99702 => self.sbo_consistency,
            80501 | 80601 | 80701 | 80702 | 81121 => self.modeling_practice,
            10402
            | 10801
            | 20204
            | 20216
            | 20301
            | 20303
            | 20304
            | 20305
            | 20308
            | 20401
            | 20601
            | 20609..=20611
            | 20617
            | 20705
            | 20801..=20803
            | 20901..=20904
            | 20906
            | 20912
            | 21001
            | 21101
            | 21107
            | 21111
            | 21121
            | 21173
            | 21201..=21203
            | 21211..=21213 => self.general_consistency,
            _ => true,
        }
    }
}
