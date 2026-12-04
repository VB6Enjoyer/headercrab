//! Conversion between stars (0–5) and the value Windows stores in
//! `System.Rating` (1–99, with 0 or no value meaning unrated).

use crate::{Error, Result};

/// The values Explorer writes for 1 to 5 stars.
const STAR_VALUES: [u32; 5] = [1, 25, 50, 75, 99];

/// Converts stars to the stored value. `0` stars means "clear the rating",
/// returned as `None`.
pub fn stars_to_windows(stars: u8) -> Result<Option<u32>> {
    match stars {
        0 => Ok(None),
        1..=5 => Ok(Some(STAR_VALUES[usize::from(stars) - 1])),
        _ => Err(Error::InvalidRating(stars)),
    }
}

/// Converts a stored value to stars, using the same ranges Explorer uses,
/// so files rated by other programs (e.g. 80 or 90) still show sensibly.
pub fn windows_to_stars(value: u32) -> u8 {
    match value {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_star_count() {
        for stars in 1..=5 {
            let stored = stars_to_windows(stars).unwrap().unwrap();
            assert_eq!(windows_to_stars(stored), stars);
        }
    }

    #[test]
    fn zero_stars_clears() {
        assert_eq!(stars_to_windows(0).unwrap(), None);
        assert_eq!(windows_to_stars(0), 0);
    }

    #[test]
    fn rejects_more_than_five_stars() {
        assert!(matches!(stars_to_windows(6), Err(Error::InvalidRating(6))));
    }

    #[test]
    fn maps_values_from_other_programs() {
        assert_eq!(windows_to_stars(80), 4);
        assert_eq!(windows_to_stars(90), 5);
        assert_eq!(windows_to_stars(100), 5);
    }
}
