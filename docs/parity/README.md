# Parity Ledger

These numbers count manually assigned statuses. They cannot tell you how closely a match feels like Steam CS 1.6. See the [Build 10210 audit (RU)](../PARITY_HONEST_ASSESSMENT.md) for measured results, failures and untested scenarios.

`weights.toml` assigns category weights summing to 100 across all 15 categories (`wire`, `usermsg`, `delta`, `tempents`, `entities`, `weapons`, `movement`, `cvars`, `render`, `sound`, `ui`, `engine`, `bots`, `web`, `mods`). Each `<category>.toml` lists `[[item]]` entries with `id`, `status`, and optional `evidence`.

## Intended meaning of each status

- `missing`: unimplemented or payload-skipping stub only.
- `implemented`: working implementation without dedicated assertion coverage.
- `tested`: asserted by an automated test named in `evidence`.
- `verified`: compared against retail Steam CS 1.6 (Protocol 48, Build 10210) with a golden-capture test or dated checklist line in `evidence`.

The [scorer](../../xtask/src/parity.rs) counts each row at its own level and every lower level. It multiplies each category's fraction by its weight and adds the results. A behavior absent from every file contributes nothing to either count. A fully populated ledger can therefore show 100% `implemented` with major player-visible gaps.

Only `verified` requires nonempty evidence. The CLI reads the files without running the cited tests. `--min` compares the unrounded weighted share of `verified` rows with the threshold. Live comparisons must be reported separately.

## Commands

```bash
cargo xtask parity                                        # per-category and total score
cargo xtask parity --min 25                               # exit 1 if verified % < 25
cargo xtask parity import-names <category> <dump-file>    # import names as missing
```
