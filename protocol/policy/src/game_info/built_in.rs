//! The pictures a PC brings itself: a grey box, a desktop, Steam's mark. A host answers a request for
//! a cover with one of them where nobody set another, never with "there is none", so Nightjar knows
//! them by their content and shows the app's own tile, on every PC and also on one that is never
//! updated.
//!
//! The files are Sunshine's (`src_assets/common/assets` in <https://github.com/LizardByte/Sunshine>);
//! Rubylight up to 8.1.0, Apollo and Vibepollo ship them unchanged, so one list serves every host.
//! Below is each version Sunshine has shipped, by the day it came, and Apollo's picture of its
//! "Virtual Display" entry, drawn in the same style.

use serde::Serialize;

/// One version of one of the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BuiltIn {
    #[serde(skip)]
    pub file: &'static str,
    /// The day it was added to its host's repository.
    #[serde(skip)]
    pub since: &'static str,
    /// Its size: a file of another size need not be read to know that it is none of these.
    pub bytes: u64,
    /// Its SHA-256 in lower-case hex.
    pub sha256: &'static str,
}

const fn of(file: &'static str, since: &'static str, bytes: u64, sha256: &'static str) -> BuiltIn {
    BuiltIn {
        file,
        since,
        bytes,
        sha256,
    }
}

pub const BUILT_IN: [BuiltIn; 12] = [
    of(
        "box.png",
        "2019-12-03",
        53_404,
        "917a787ba5838b934c30512ec497276875fad66500ea0d65d15a3351fcfee3df",
    ),
    of(
        "box.png",
        "2020-01-17",
        998,
        "f5992b68a72ef6f74c6e4970d0eb081fd7c51e8b5556c6a3f87dc414fda0473b",
    ),
    of(
        "box.png",
        "2023-10-15",
        680,
        "d9164ebd069b5f735eb8efc557801778498da37f572ef70e3d35604739e6c613",
    ),
    of(
        "steam.png",
        "2022-01-18",
        47_373,
        "bc68e73fc3c8f892e66a41fab79e9a5b5cce6e80acf14ad5ed5868b36a42005d",
    ),
    of(
        "steam.png",
        "2022-02-02",
        25_012,
        "14bbcb8b3fb988d9968d1a329114d2b0d4f014db3b7d1283098e3c07be1ed2aa",
    ),
    of(
        "steam.png",
        "2022-12-30",
        51_024,
        "4b146c43c6e867b49b0af721c3f9c87336b5f1ef7da56a4c5fc2e4e5fcbf337a",
    ),
    of(
        "steam.png",
        "2023-10-15",
        24_833,
        "ed59b134e64597baeb109a3567ad7c29936e77d0074398a5ad23606fb48d3108",
    ),
    of(
        "desktop.png",
        "2022-12-30",
        31_433,
        "1ed8572791f12c9328618a568628695938ac7a624738867760b08f35c74e3c0e",
    ),
    of(
        "desktop.png",
        "2023-10-15",
        8_231,
        "477c3fbcd1e9c796a0e23bd201220706c30cd787e5be5753f9e0d385b7577761",
    ),
    of(
        "desktop-alt.png",
        "2022-12-30",
        32_211,
        "f7901de2dec622ca2b5e896dd9f52391798b2ae3f72010e78898599c80676cdb",
    ),
    of(
        "desktop-alt.png",
        "2023-10-15",
        8_737,
        "d78b2200827aee21f1d5549e229d8629d711558348737b1dd6456ebf30b1a418",
    ),
    of(
        "virtual_desktop.png",
        "2024-08-19",
        98_678,
        "8ebcf8363453673ba309597980bdbedacc85347376d580cf90c320a47f1a9398",
    ),
];

/// Whether a picture of `bytes` bytes is one of them. `sha256` gives its digest in lower-case hex and
/// is asked only when the size fits, so a game's own cover is never hashed.
pub fn is_built_in(bytes: u64, sha256: impl FnOnce() -> String) -> bool {
    let mut same_size = BUILT_IN.iter().filter(|p| p.bytes == bytes).peekable();
    if same_size.peek().is_none() {
        return false;
    }
    let digest = sha256();
    same_size.any(|p| p.sha256 == digest)
}
