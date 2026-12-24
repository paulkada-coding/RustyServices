//! How much an entry uses, as the background of its cell: pale yellow for a little, towards red for a lot. The number
//! itself says the same thing, so nothing depends on seeing the colour.
//!
//! The idea and the colours come from `src/procs/heat.rs` of HyperTask (<https://github.com/gelenmedya/hypertask>),
//! Copyright (c) 2026 denfry, MIT: see `docs/third-party.md`. The scales are different, because services are mostly idle.

use gpui_kit::{Hsla, hsla};

const MB: f64 = 1_048_576.;

/// From 0, no colour, to 1, the strongest one. Below `floor` there is no colour at all: idle entries stay plain.
fn intensity(value: f64, floor: f64, full: f64) -> f32 {
    // A number that is not known is not above anything.
    if value >= floor { (value / full).min(1.) as f32 } else { 0. }
}

/// A percentage of the whole PC, full at 25: more than one core of most computers, which for a service is a lot.
pub fn cpu(percentage: f32) -> f32 {
    intensity(percentage.into(), 0.5, 25.)
}

/// In absolute numbers, full at 1 GB: a share of the memory of the PC would leave almost every service plain.
pub fn memory(bytes: u64) -> f32 {
    intensity(bytes as f64, 50. * MB, 1024. * MB)
}

/// The background for an intensity. It is stronger in the light theme, where a pale yellow would not be seen.
pub fn fill(intensity: f32, dark: bool) -> Option<Hsla> {
    if intensity <= 0. {
        return None;
    }
    let hue = (48. - 38. * intensity) / 360.;
    let (lightness, alpha) =
        if dark { (0.56, 0.16 + 0.5 * intensity) } else { (0.55, 0.22 + 0.58 * intensity) };
    Some(hsla(hue, 0.95, lightness, alpha))
}

#[cfg(test)]
mod tests {
    use super::{MB, cpu, fill, memory};
    use crate::look::{Palette, contrast, over};

    #[test]
    fn idle_services_stay_plain() {
        assert_eq!((cpu(0.), cpu(0.4), cpu(f32::NAN)), (0., 0., 0.));
        assert_eq!((memory(0), memory((49. * MB) as u64)), (0., 0.));
        assert_eq!(fill(0., true), None);
    }

    #[test]
    fn more_use_is_more_colour_up_to_a_limit() {
        assert!(cpu(0.5) > 0. && cpu(0.5) < cpu(5.));
        assert_eq!((cpu(12.5), cpu(25.), cpu(100.)), (0.5, 1., 1.));
        assert!(memory((60. * MB) as u64) > 0.);
        assert_eq!((memory(512 << 20), memory(1 << 30), memory(8 << 30)), (0.5, 1., 1.));
        for dark in [false, true] {
            let (low, high) = (fill(0.1, dark).unwrap(), fill(1., dark).unwrap());
            assert!(high.a > low.a && high.h < low.h, "stronger, and towards red");
        }
    }

    #[test]
    fn the_number_can_be_read_on_every_colour() {
        for (dark, palette) in [(false, Palette::light()), (true, Palette::dark())] {
            for step in 1..=20 {
                let fill = fill(step as f32 / 20., dark).unwrap();
                for row in [
                    palette.content,
                    over(palette.stripe, palette.content),
                    over(palette.selection, palette.content),
                ] {
                    let contrast = contrast(palette.text, over(fill, row));
                    assert!(contrast >= 4.5, "{contrast} at {step} of 20, dark: {dark}");
                }
            }
        }
    }
}
