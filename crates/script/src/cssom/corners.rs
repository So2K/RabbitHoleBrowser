//! Computed CSS corner shorthands and longhands.
use super::{combine_box, position_css, ComputedStyle};

fn shortest(values: &[String]) -> String {
    if let [v] = values {
        v.clone()
    } else {
        combine_box(&values.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default()
    }
}

pub(super) fn shapes(s: &ComputedStyle, indices: &[usize]) -> String {
    let values: Vec<_> = indices.iter().map(|&i| {
        let k = s.corner_shape[i].parameter();
        match k {
            f32::INFINITY => "superellipse(infinity)".to_string(),
            f32::NEG_INFINITY => "superellipse(-infinity)".to_string(),
            _ => format!("superellipse({k})"),
        }
    }).collect();
    shortest(&values)
}

/// Radii in each axis are compressed independently. An identical vertical
/// sequence is implicit. Preserve percentage and math values.
pub(super) fn radii(s: &ComputedStyle, indices: &[usize]) -> String {
    let x = shortest(&indices.iter().map(|&i| position_css(&s.border_radii[i].0)).collect::<Vec<_>>());
    let y = shortest(&indices.iter().map(|&i| position_css(&s.border_radii[i].1)).collect::<Vec<_>>());
    if x == y { x } else if indices.len() == 1 { format!("{x} {y}") } else { format!("{x} / {y}") }
}
