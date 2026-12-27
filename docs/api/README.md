# Sources of the function reference

`cargo xtask docs-build` makes the pages below `docs/` of the website. They come from the source:

- `sdk/python/cs16.pyi`: every class, function and field with its description,
- `crates/cs-mod-sdk`, `sdk/cpp` and `sdk/go`: how the other languages write the same function,
- `crates/cs-mod-host`: the permission that a function needs,
- the files of this folder: what no source says.

| File | What it holds |
| --- | --- |
| `topics.toml` | the pages of the reference and the names on each |
| `hooks.toml` | for each hook: its fields, what may be changed, what a return value does, an example |
| `calls.toml` | which functions of the server stand behind a name of the stub, where the source does not say it |
| `amxx-names.toml` | the names of the AMX Mod X includes that `docs/dev/plugin-core.md` counts as "all" |
| `amxx-links.toml` | for a function of ours the AMX Mod X names that lead to it, where the text of neither names the other |
| `ai-rules.md` | the first part of the AI prompt |

## The form of a description

A docstring in the stub. Every part but the first is left out when there is nothing to say.

```python
def add_round(self, center: Vec3, radius: float, height: Optional[float] = None) -> int:
    """Adds a round place. The first sentence stands in lists.

    Args:
        center: the middle, in units of the map
        radius: 0 to 65536 units
        height: how far it reaches up and down. Default None: no end
    Returns:
        The number of the place.
    Permission: entities
    Note: One line for each note.
    Example:
        ring = heal.add_round(player.origin, 128)
    AMXX: names, of, natives
    """
```

A field has its text as a string on the line after it. A function with several forms has its text at the first one.
`cargo test -p xtask` fails when a name has no text, when a parameter is not described, when a function has no example, and when a permission is not the one that the server asks for.
