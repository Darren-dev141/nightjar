//! The no-art tile's choices, the same on every client: a game without a cover always gets the same
//! hue and facets. Rubylight's console picks a generated cover's hue the same way, so one title has
//! one colour everywhere.

/// FNV-1a over the title's lowercase UTF-8.
pub fn title_hash(title: &str) -> u32 {
    let mut hash = 0x811C_9DC5u32;
    for byte in title.to_lowercase().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// How many hues a tile can have: `tile.pair0` to `tile.pair7`.
pub const TILE_HUES: u32 = 8;

/// Which `tile.pair<N>` hue the hash picks, by the rule the console's generated covers use.
pub fn tile_pair(hash: u32) -> usize {
    (((hash >> 5) ^ hash) % TILE_HUES) as usize
}

/// One flat face of the tile's stone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileFacet {
    /// Corners as fractions of the tile's width and height.
    pub corners: [[f32; 2]; 3],
    /// White at this strength above zero, black at its absolute value below.
    pub light: f32,
}

/// The four faces drawn over the hue's gradient. They meet at one off-centre point, the light comes
/// from the top start, and the lower part stays dark enough for the name.
pub fn tile_facets(hash: u32) -> [TileFacet; 4] {
    const MEET: [[f32; 2]; 4] = [[0.64, 0.30], [0.34, 0.36], [0.72, 0.42], [0.44, 0.24]];
    let meet = MEET[((hash >> 8) % 4) as usize];
    let start = [0.0, 0.62 + 0.04 * ((hash >> 10) % 4) as f32];
    let end = [1.0, 0.66 + 0.04 * ((hash >> 12) % 4) as f32];
    let face = |a, b, light| TileFacet {
        corners: [meet, a, b],
        light,
    };
    [
        face([0.0, 0.0], [1.0, 0.0], 0.10),
        face([0.0, 0.0], start, 0.05),
        face([1.0, 0.0], end, -0.08),
        face(start, end, -0.16),
    ]
}

/// Where the tile's disc sits, as fractions of its width and height.
pub fn tile_disc_center(hash: u32) -> [f32; 2] {
    const CENTERS: [[f32; 2]; 4] = [[0.74, 0.62], [0.26, 0.7], [0.8, 0.42], [0.5, 0.78]];
    CENTERS[((hash >> 8) % 4) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUES: [(&str, usize); 8] = [
        ("Ashen Crown", 2),
        ("Starfall Vanguard", 1),
        ("Skybound", 6),
        ("Tidebreaker", 6),
        ("Frost Peak", 6),
        ("Wayfarer", 2),
        ("Desktop", 6),
        ("Lunar Base", 7),
    ];

    #[test]
    fn the_hash_is_fnv_1a_and_ignores_case() {
        assert_eq!(title_hash(""), 0x811C_9DC5);
        assert_eq!(title_hash("a"), 0xE40C_292C);
        assert_eq!(title_hash("Frost Peak"), title_hash("frost peak"));
    }

    #[test]
    fn hues_match_the_consoles_generated_covers() {
        // The same titles through coverPalette() in rust/web/src/components/library/cover-generator.ts.
        for (title, hue) in HUES {
            assert_eq!(tile_pair(title_hash(title)), hue, "{title}");
        }
    }

    #[test]
    fn hue_facets_and_disc_stay_on_the_tile() {
        for title in ["Frost Peak", "Wayfarer", "Tavern Duel", "日本語"] {
            let hash = title_hash(title);
            assert!(tile_pair(hash) < TILE_HUES as usize);
            for facet in tile_facets(hash) {
                assert!(facet.light.abs() <= 0.16);
                assert!(
                    facet
                        .corners
                        .iter()
                        .flatten()
                        .all(|at| (0.0..=1.0).contains(at))
                );
            }
            let [x, y] = tile_disc_center(hash);
            assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        }
    }
}
