//! The single list of business modules (INTEGRATION section 4).
//! Empty in M0-06; later modules add one line each.

use platform::ModuleDef;

pub const MODULES: &[ModuleDef] = &[catalog::module(), stats::module()];
