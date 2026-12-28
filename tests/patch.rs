// patch testing
// original: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use phoenix_packer::patch::{PatchError, patch_access, patch_experiments, patch_expiry};

const ORIGINAL: &[u8] = include_bytes!("fixtures/original.bin");
const ACCESS: &[u8] = include_bytes!("fixtures/access.bin");
const EXPIRY: &[u8] = include_bytes!("fixtures/expiry.bin");
const EXPERIMENTS: &[u8] = include_bytes!("fixtures/experiments.bin");

#[test]
fn matches_the_original_patcher() {
    let mut exe = ORIGINAL.to_vec();
    patch_access(&mut exe).unwrap();
    assert!(exe == ACCESS);
    patch_expiry(&mut exe).unwrap();
    assert!(exe == EXPIRY);
    patch_experiments(&mut exe).unwrap();
    assert!(exe == EXPERIMENTS);
}

#[test]
fn leaves_unknown_builds_untouched() {
    let mut exe = ORIGINAL.to_vec();
    let week = (7u32 * 24 * 60 * 60 * 1000).to_le_bytes();
    for name in [&b"phoenix-app-access"[..], b"DESKTOP_EXPERIMENTS", &week] {
        while let Some(at) = exe.windows(name.len()).position(|window| window == name) {
            exe[at] = b'_';
        }
    }
    let before = exe.clone();
    for patch in [|exe: &mut [u8]| patch_access(exe).map(drop), patch_expiry, patch_experiments] {
        assert!(matches!(patch(&mut exe), Err(PatchError::Unsupported(_))));
    }
    assert!(exe == before);
}

#[test]
fn survives_truncated_files() {
    for len in (0..ORIGINAL.len()).step_by(97) {
        let mut exe = ORIGINAL[..len].to_vec();
        let _ = patch_access(&mut exe);
        let _ = patch_expiry(&mut exe);
        let _ = patch_experiments(&mut exe);
    }
}
