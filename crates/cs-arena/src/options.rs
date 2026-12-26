//! The command line.

use std::path::PathBuf;

use crate::honest::Vary;

pub const USAGE: &str = "\
usage: cargo xtask bots arena [options]
       cargo xtask bots arena --honest [options]
  --map NAME           a map; may be given more than once (de_dust2)
  --maps all|A,B,C     all 25 original maps, or a list
  --rounds N           rounds on each map, shared by the halves (60)
  --half N             rounds of a half, then the sides change (15)
  --players N          bots in each team (5)
  --a \"CVAR=V,...\"     settings of side A
  --b \"CVAR=V,...\"     settings of side B
  --set \"CVAR=V,...\"   settings of the server, for both sides
  --seed N             where the random numbers start (1)
  --jobs N             halves played side by side (half of the processors)
  --stuck N            places shown for each map where bots were stuck (3)
  --need-b PCT         exit code 1 unless B surely won more than PCT percent of the rounds
  --gamedir DIR        the game folder (else CS16_GAMEDIR, else the installed game)
  --honest             instead of a match: do bots react to what they cannot see or hear? Every
                       game is played twice, with something else hidden (uses --map, --set,
                       --players, --seed, --jobs, --gamedir)
  --games N            pairs of games for each hidden thing and map, with --honest (4)
  --secs N             seconds of each of these games (120)
exit code: 0 played, or no game files; 1 --need-b not met, bots that knew too much, or a half
that broke off; 2 wrong options";

/// The maps the game came with.
pub const ORIGINAL_MAPS: [&str; 25] = [
    "as_oilrig",
    "cs_747",
    "cs_assault",
    "cs_backalley",
    "cs_estate",
    "cs_havana",
    "cs_italy",
    "cs_militia",
    "cs_office",
    "cs_siege",
    "de_airstrip",
    "de_aztec",
    "de_cbble",
    "de_chateau",
    "de_dust",
    "de_dust2",
    "de_inferno",
    "de_nuke",
    "de_piranesi",
    "de_prodigy",
    "de_storm",
    "de_survivor",
    "de_torn",
    "de_train",
    "de_vertigo",
];

pub type Settings = Vec<(String, String)>;

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub maps: Vec<String>,
    pub rounds: u32,
    pub half: u32,
    pub players: u8,
    pub a: Settings,
    pub b: Settings,
    pub set: Settings,
    pub seed: u32,
    pub jobs: usize,
    pub stuck: usize,
    pub need_b: Option<f64>,
    pub gamedir: Option<PathBuf>,
    /// Look for bots that know what is hidden, instead of a match.
    pub honest: bool,
    pub kinds: Vec<Vary>,
    pub games: u32,
    pub secs: u32,
    /// The bots of [`honest`](crate::honest) are made to cheat, to see that it is found out.
    pub cheat: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            maps: vec!["de_dust2".to_string()],
            rounds: 60,
            half: 15,
            players: 5,
            a: Vec::new(),
            b: Vec::new(),
            set: Vec::new(),
            seed: 1,
            jobs: std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2)),
            stuck: 3,
            need_b: None,
            gamedir: None,
            honest: false,
            kinds: Vary::ALL.map(|(vary, _)| vary).to_vec(),
            games: 4,
            secs: 120,
            cheat: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Run(Box<Options>),
}

fn number<T: std::str::FromStr + PartialOrd>(
    name: &str,
    text: &str,
    least: T,
    most: T,
) -> Result<T, String> {
    text.parse()
        .ok()
        .filter(|n| *n >= least && *n <= most)
        .ok_or_else(|| format!("{name}: `{text}` is no number in its range"))
}

/// `name=value,name=value`.
pub fn settings(text: &str) -> Result<Settings, String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                Ok((name.trim().to_ascii_lowercase(), value.trim().to_string()))
            }
            _ => Err(format!("`{part}` is not CVAR=VALUE")),
        })
        .collect()
}

impl Command {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut o = Options::default();
        let mut maps: Vec<String> = Vec::new();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if matches!(arg.as_str(), "--help" | "-h") {
                return Ok(Self::Help);
            }
            if arg == "--honest" {
                o.honest = true;
                continue;
            }
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--map" | "--maps" => match value()?.as_str() {
                    "all" => maps.extend(ORIGINAL_MAPS.map(String::from)),
                    list => maps.extend(
                        list.split(',')
                            .map(|m| m.trim().to_string())
                            .filter(|m| !m.is_empty()),
                    ),
                },
                "--rounds" => o.rounds = number(&arg, &value()?, 1, 100_000)?,
                "--half" => o.half = number(&arg, &value()?, 1, 1000)?,
                "--players" => o.players = number(&arg, &value()?, 1, 16)?,
                "--a" => o.a = settings(&value()?)?,
                "--b" => o.b = settings(&value()?)?,
                "--set" => o.set = settings(&value()?)?,
                "--seed" => o.seed = number(&arg, &value()?, 0, u32::MAX)?,
                "--jobs" => o.jobs = number(&arg, &value()?, 1, 256)?,
                "--stuck" => o.stuck = number(&arg, &value()?, 0, 1000)?,
                "--need-b" => o.need_b = Some(number(&arg, &value()?, 0.0, 100.0)?),
                "--games" => o.games = number(&arg, &value()?, 1, 1000)?,
                "--secs" => o.secs = number(&arg, &value()?, 10, 3600)?,
                "--gamedir" => o.gamedir = Some(value()?.into()),
                other => return Err(format!("unknown option `{other}`")),
            }
        }
        if !maps.is_empty() {
            let mut seen = std::collections::BTreeSet::new();
            maps.retain(|m| seen.insert(m.clone()));
            o.maps = maps;
        }
        Ok(Self::Run(Box::new(o)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str]) -> Result<Command, String> {
        Command::parse(line.iter().map(ToString::to_string))
    }

    #[test]
    fn the_command_line_of_the_docs() {
        let Ok(Command::Run(o)) = parse(&[
            "--map",
            "de_dust2",
            "--rounds",
            "60",
            "--a",
            "bot_brain=0,bot_difficulty=3",
            "--b",
            "bot_brain=1, BOT_difficulty = 3",
            "--seed",
            "1",
            "--jobs",
            "8",
        ]) else {
            panic!("not understood");
        };
        assert_eq!(o.maps, ["de_dust2"]);
        assert_eq!((o.rounds, o.seed, o.jobs), (60, 1, 8));
        assert_eq!(o.a[0], ("bot_brain".to_string(), "0".to_string()));
        assert_eq!(o.b[1], ("bot_difficulty".to_string(), "3".to_string()));
    }

    #[test]
    fn all_maps_and_lists() {
        let Ok(Command::Run(o)) = parse(&["--maps", "all"]) else {
            panic!()
        };
        assert_eq!(o.maps.len(), 25);
        let Ok(Command::Run(o)) = parse(&["--maps", "de_dust, cs_italy,de_dust"]) else {
            panic!()
        };
        assert_eq!(o.maps, ["de_dust", "cs_italy"]);
    }

    #[test]
    fn a_look_for_cheats_needs_no_value() {
        let Ok(Command::Run(o)) = parse(&["--honest", "--games", "2", "--secs", "60"]) else {
            panic!()
        };
        assert!(o.honest && !o.cheat);
        assert_eq!((o.games, o.secs), (2, 60));
    }

    #[test]
    fn nonsense_is_refused() {
        for line in [
            &["--rounds", "0"][..],
            &["--rounds"],
            &["--jobs", "x"],
            &["--a", "bot_brain"],
            &["--players", "17"],
            &["--need-b", "101"],
            &["--frobnicate"],
        ] {
            assert!(parse(line).is_err(), "{line:?}");
        }
    }
}
