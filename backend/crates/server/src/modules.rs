//! The single list of business modules (INTEGRATION section 4, PL-01):
//! every crate in graph order, each crate's own definition first, then its
//! parts, so the definitions of one crate stand together.

use platform::ModuleDef;

/// All eleven module crates, each one after those it depends on.
#[must_use]
pub fn modules() -> Vec<ModuleDef> {
    let mut modules = Vec::new();
    modules.push(governance::module());
    modules.extend_from_slice(governance::api::PARTS);
    modules.push(identity::module());
    modules.extend_from_slice(identity::api::PARTS);
    modules.push(media::module());
    modules.extend_from_slice(media::api::PARTS);
    modules.push(catalog::module());
    modules.extend_from_slice(catalog::api::PARTS);
    modules.push(library::module());
    modules.extend_from_slice(library::api::PARTS);
    modules.push(community::module());
    modules.extend_from_slice(community::api::PARTS);
    modules.push(stats::module());
    modules.extend_from_slice(stats::api::PARTS);
    modules.push(discovery::module());
    modules.extend_from_slice(discovery::api::PARTS);
    modules.push(moderation::module());
    modules.extend_from_slice(moderation::api::PARTS);
    modules.push(notify::module());
    modules.extend_from_slice(notify::api::PARTS);
    modules.push(crate::community_demo::module());
    modules.push(console::module());
    modules.extend_from_slice(console::api::PARTS);
    modules
}
