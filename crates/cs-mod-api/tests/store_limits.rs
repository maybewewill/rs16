//! Vaults and leaderboards are saved as one file each, and a file that is too large is not read
//! at the next start: every write stays below that.

#![cfg(feature = "services")]

use cs_mod_api::services::{LeaderboardStore, NVaultStore};

/// A byte that takes six in the file.
const WIDE: &str = "\u{1}";

#[test]
fn what_the_vaults_take_is_read_again() {
    let mut store = NVaultStore::new();
    let value = WIDE.repeat(4000);
    let mut kept = 0;
    for vault in ["bank", "stats"] {
        let handle = store.open(vault);
        for n in 0..1000 {
            if !store.set(handle, format!("k{n}"), value.clone(), 1) {
                break;
            }
            kept += 1;
        }
    }
    assert!(kept > 100, "{kept}");
    let mut read = NVaultStore::new();
    assert_eq!(read.load_json(&store.to_json()), Ok(kept));

    // A full store still takes what is not larger than before, and space that is made is used.
    let bank = store.open("bank");
    assert!(store.set(bank, "k0", value.clone(), 2));
    assert!(!store.pset(bank, "one more", value.clone()));
    assert!(store.remove(bank, "k0"));
    assert!(store.pset(bank, "one more", value));
}

#[test]
fn what_the_leaderboards_take_is_read_again() {
    let mut board = LeaderboardStore::new();
    let payload = WIDE.repeat(4000);
    for n in 0..1000 {
        board.upsert("kills", format!("p{n}"), 1.0e300, payload.clone());
    }
    let kept = board.count("kills");
    assert!(kept > 100, "{kept}");
    let mut read = LeaderboardStore::new();
    assert_eq!(read.load_json(&board.to_json()), Ok(kept));

    board.upsert("kills", "p0", 5.0, payload.clone());
    assert_eq!(board.rank("kills", "p0").map(|(e, _)| e.score), Some(5.0));
    assert!(board.remove("kills", "p1"));
    board.upsert("kills", "one more", 2.0, payload);
    assert!(board.rank("kills", "one more").is_some());
}
