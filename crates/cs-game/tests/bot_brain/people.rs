//! What the settings say about people and their bots.

use super::common::command;
use super::{Team, bots, field, team};

/// `bot_allow_rogues`: a few in each round do not listen to a person of their team.
#[test]
fn loners_do_not_regroup() {
    let mut came = Vec::new();
    for loners in [0, 1] {
        let mut b = field(1, 3, 1);
        let line = format!("bot_allow_rogues {loners}");
        let _ = b.server.console_command(&line);
        let cts = team(&mut b, Team::Ct);
        let mut sum = 0;
        for _ in 0..12 {
            b.run(|g, eng| {
                g.restart_round_now(eng);
                assert!(g.spawn_player(eng, 0, Team::Ct, 0));
                g.end_freeze_period(eng);
            });
            b.step(150);
            command(&mut b, 0, "regroup");
            b.step(30);
            let all = cts.clone();
            sum += b.run(move |g, _| {
                let doing = |id: &&u8| bots::smart_doing(g.state(), **id) == Some("escort");
                all.iter().filter(doing).count()
            });
        }
        came.push(sum);
    }
    assert_eq!(came[0], 36, "{came:?}");
    assert!((18..36).contains(&came[1]), "{came:?}");
}
