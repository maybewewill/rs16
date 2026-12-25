//! The map itself: its size, its light, and what the original's own loader has room for.

use cs_assets::bsp::BspMap;

use super::{Report, Severity};

/// The largest and smallest coordinate the original protocol can say.
const PROTOCOL_COORD: f32 = 4096.0;

pub(super) fn check(bsp: &BspMap, raw: &[u8], report: &mut Report) {
    report.number("entities_in_file", bsp.entities.len());
    report.number("brush_models", bsp.models.len().saturating_sub(1));
    report.number("faces", bsp.faces.len());
    report.number("textures", bsp.textures.len());
    report.number("leafs", bsp.leafs.len());
    report.number("clipnodes", bsp.clipnodes.len());
    report.number("spawns", bsp.spawns.len());
    if raw.len() > 64 * 1024 * 1024 {
        report.problem(
            Severity::Warning,
            "file",
            "The file is larger than 64 MB, which our own client does not download.",
            Vec::new(),
        );
    }
    if bsp.models.is_empty() || bsp.nodes.is_empty() || bsp.leafs.is_empty() {
        report.problem(
            Severity::Error,
            "file",
            "The map has no rooms in it: the part that says where the walls are is empty.",
            Vec::new(),
        );
    }
    // Not the box of the world: some compilers wrote one of 9000 units around a small map.
    let corners = bsp.vertices_raw.iter().map(|v| v.abs().max_element());
    let reach = corners.fold(0.0, f32::max);
    report.number("reach", reach.round());
    if reach > PROTOCOL_COORD {
        report.problem(
            Severity::Warning,
            "size",
            format!(
                "The map reaches {reach:.0} units from its middle. The original game can only show things up to 4096 units away from it."
            ),
            Vec::new(),
        );
    }
    light(bsp, report);
}

fn light(bsp: &BspMap, report: &mut Report) {
    let lit: Vec<_> = bsp
        .faces
        .iter()
        .filter(|face| face.lightmap_offset >= 0 && face.styles[0] != 255)
        .collect();
    report.number("lit_faces", lit.len());
    report.number("lightmap_faces", bsp.lightmap_atlas.packed_faces);
    let mut styles: Vec<u8> = lit
        .iter()
        .flat_map(|face| face.styles)
        .filter(|&style| style != 255)
        .collect();
    styles.sort_unstable();
    styles.dedup();
    report.number("light_styles", styles.len());
    if bsp.lighting.is_empty() {
        report.problem(
            Severity::Warning,
            "light",
            "The map has no light of its own (it was built without the light step), so everything is fully bright.",
            Vec::new(),
        );
    }
}
