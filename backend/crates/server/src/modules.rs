//! The single list of business modules (INTEGRATION section 4, PL-01).

use platform::ModuleDef;

/// Every module in the order of the dependency graph: what belongs to no part, then its parts.
#[must_use]
pub fn modules() -> Vec<ModuleDef> {
    let crates: [(ModuleDef, &[ModuleDef]); 11] = [
        (governance::module(), governance::api::PARTS),
        (identity::module(), identity::api::PARTS),
        (media::module(), media::api::PARTS),
        (catalog::module(), catalog::api::PARTS),
        (library::module(), library::api::PARTS),
        (community::module(), community::api::PARTS),
        (stats::module(), stats::api::PARTS),
        (discovery::module(), discovery::api::PARTS),
        (moderation::module(), moderation::api::PARTS),
        (notify::module(), notify::api::PARTS),
        (console::module(), console::api::PARTS),
    ];
    crates
        .into_iter()
        .flat_map(|(module, parts)| std::iter::once(module).chain(parts.iter().copied()))
        .collect()
}
