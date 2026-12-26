"""PEP 484 type stubs for the `cs16-rs` pure-Rust zero-compile Python 3 plugin API.

Place `sdk/python` on your editor's `python.analysis.extraPaths` (VS Code / Pylance) or
mark it as a Sources Root in PyCharm for full IntelliSense and static type checking.
"""

import builtins
from typing import Any, Callable, Iterable, Iterator, Optional, Sequence, Tuple, TypeVar, Union, overload

_F = TypeVar("_F", bound=Callable[..., Any])
Vec3 = Tuple[float, float, float]
Rgb = Union[Tuple[int, int, int], int]
Rgba = Union[Tuple[int, int, int, int], Tuple[int, int, int], int]


class Color:
    """Counter-Strike 1.6 chat color bytes and GoldSrc menu color escape sequences."""

    DEFAULT: str = "\x01"
    NORMAL: str = "\x01"
    YELLOW: str = "\x01"
    TEAM: str = "\x03"
    GREEN: str = "\x04"

    MENU_YELLOW: str = "\\y"
    MENU_WHITE: str = "\\w"
    MENU_RED: str = "\\r"
    MENU_GREY: str = "\\d"
    MENU_RIGHT: str = "\\R"


class HookAction:
    """ReAPI-style control-flow directives returned by `@mod.hook` and `@mod.chat_command`."""

    CONTINUE: int = 0
    HANDLED: int = 1
    OVERRIDE: int = 2
    SUPERCEDE: int = 3


class HookPhase:
    """Pre or Post hook execution phase."""

    PRE: int = 0
    POST: int = 1


class HookId:
    """ABI v2 hook identifiers accepted by `@mod.hook(...)` (or use snake_case string names)."""

    SERVER_ACTIVATE: int = 1
    SERVER_DEACTIVATE: int = 2
    SPAWN_ENTITY: int = 3
    CLIENT_CONNECT: int = 4
    CLIENT_PUT_IN_SERVER: int = 5
    CLIENT_DISCONNECT: int = 6
    CLIENT_COMMAND: int = 7
    CLIENT_USERINFO_CHANGED: int = 8
    RUN_USERCMD: int = 9
    POST_USERCMD: int = 10
    START_FRAME: int = 11
    THINK: int = 12
    TOUCH: int = 13
    BLOCKED: int = 14
    UPDATE_CLIENT_DATA: int = 15
    GET_WEAPON_DATA: int = 16
    SERVER_COMMAND: int = 17
    ADD_TO_FULL_PACK: int = 18
    MAP_KEY_VALUES: int = 19
    CLIENT_AUTHORIZED: int = 20
    CLIENT_CVAR_VALUE: int = 21
    CVAR_CHANGED: int = 22
    LOG_EVENT: int = 23
    USER_MESSAGE: int = 24
    ENTITY_USE: int = 25
    SET_MODEL: int = 26
    PLAYER_DEATH: int = 30
    ROUND_START: int = 31
    PLAYER_SPAWN: int = 32
    PLAYER_TAKE_DAMAGE: int = 33
    PLAYER_KILLED: int = 34
    PLAYER_PRE_THINK: int = 35
    PLAYER_POST_THINK: int = 36
    PLAYER_JUMP: int = 37
    PLAYERS_SHOULD_COLLIDE: int = 38
    CAN_BUY_ITEM: int = 39
    CAN_HAVE_PLAYER_ITEM: int = 40
    WEAPON_DEPLOY: int = 41
    WEAPON_PRIMARY_ATTACK: int = 42
    WEAPON_RELOAD: int = 43
    PLAYER_SAY: int = 44
    MENU_SELECT: int = 45
    FREEZE_TIME_END: int = 46
    ROUND_END: int = 47
    BOMB_PLANTING: int = 48
    BOMB_PLANTED: int = 49
    BOMB_DEFUSING: int = 50
    BOMB_DEFUSED: int = 51
    BOMB_EXPLODED: int = 52
    HOSTAGE_TOUCHED: int = 53
    HOSTAGE_RESCUED: int = 54
    GRENADE_THROW: int = 55
    PLAYER_TRACE_ATTACK: int = 56
    PLAYER_DUCK: int = 57
    PLAYER_RESET_MAX_SPEED: int = 58
    PLAYER_RESPAWN: int = 59
    WEAPON_SECONDARY_ATTACK: int = 60
    WEAPON_IDLE: int = 61
    WEAPON_HOLSTER: int = 62
    WEAPON_ANIMATION: int = 63
    BUY_ATTEMPT: int = 64
    ROUND_END_CHECK: int = 65
    TEAM_CHANGE: int = 66
    SPAWN_POINT: int = 67
    WEAPON_BOX_DROPPED: int = 68
    ENTITY_TAKE_DAMAGE: int = 69
    BULLET: int = 70
    REWOUND: int = 71
    PLAYER_BLIND: int = 72
    ENTITY_SOUND: int = 73
    ENG_EMIT_SOUND: int = 100
    ENG_SEND_USERMSG: int = 101
    ENG_CLIENT_PRINT: int = 102
    ENG_CENTER_PRINT: int = 103
    ENG_CREATE_ENTITY: int = 104
    ENG_REMOVE_ENTITY: int = 105
    ENG_KICK: int = 106
    ENG_CHANGE_LEVEL: int = 107


class Armor:
    """Player armor type (`CS_ARMOR_*`)."""

    NONE: int = 0
    KEVLAR: int = 1
    VESTHELM: int = 2


class Team:
    """Counter-Strike 1.6 team identifiers (`CS_TEAM_*`)."""

    UNASSIGNED: int = 0
    TERRORIST: int = 1
    T: int = 1
    CT: int = 2
    COUNTER_TERRORIST: int = 2
    SPECTATOR: int = 3
    SPEC: int = 3


class WeaponId:
    """Vanilla CS 1.6 `WeaponIdType` numeric constants."""

    NONE: int = 0
    P228: int = 1
    GLOCK: int = 2
    SCOUT: int = 3
    HEGRENADE: int = 4
    XM1014: int = 5
    C4: int = 6
    MAC10: int = 7
    AUG: int = 8
    SMOKEGRENADE: int = 9
    ELITE: int = 10
    FIVESEVEN: int = 11
    UMP45: int = 12
    SG550: int = 13
    GALIL: int = 14
    FAMAS: int = 15
    USP: int = 16
    GLOCK18: int = 17
    AWP: int = 18
    MP5N: int = 19
    MP5NAVY: int = 19
    M249: int = 20
    M3: int = 21
    M4A1: int = 22
    TMP: int = 23
    G3SG1: int = 24
    FLASHBANG: int = 25
    DEAGLE: int = 26
    SG552: int = 27
    AK47: int = 28
    KNIFE: int = 29
    P90: int = 30
    SHIELD: int = 99
    SHIELDGUN: int = 99


class Button:
    """GoldSrc `IN_*` input button bitmask flags."""

    ATTACK: int = 1 << 0
    JUMP: int = 1 << 1
    DUCK: int = 1 << 2
    FORWARD: int = 1 << 3
    BACK: int = 1 << 4
    USE: int = 1 << 5
    CANCEL: int = 1 << 6
    LEFT: int = 1 << 7
    RIGHT: int = 1 << 8
    MOVELEFT: int = 1 << 9
    MOVERIGHT: int = 1 << 10
    ATTACK2: int = 1 << 11
    RUN: int = 1 << 12
    RELOAD: int = 1 << 13


class RenderFx:
    """GoldSrc entity `renderfx` constants."""

    NONE: int = 0
    PULSE_SLOW: int = 1
    PULSE_FAST: int = 2
    HOLOGRAM: int = 16
    GLOW_SHELL: int = 19


class RenderMode:
    """GoldSrc entity `rendermode` constants."""

    NORMAL: int = 0
    TRANS_COLOR: int = 1
    TRANS_TEXTURE: int = 2
    GLOW: int = 3
    TRANS_ALPHA: int = 4
    TRANS_ADD: int = 5


class CustomWeapon:
    """Declarative custom weapon archetype registered with `mod.register_custom_weapon(...)`."""

    id: str
    id_name: str
    base_weapon: int
    display_name: str
    damage_mult: float
    cost: int

    def __init__(
        self,
        id_name: str,
        base_weapon: int = WeaponId.AK47,
        display_name: str = "",
        *,
        v_model: Optional[str] = None,
        p_model: Optional[str] = None,
        w_model: Optional[str] = None,
        fire_sound: Optional[str] = None,
        damage_mult: float = 1.0,
        clip_size: Optional[int] = None,
        deploy_speed_mult: float = 1.0,
        recoil_mult: float = 1.0,
        knockback: float = 1.0,
        cost: int = 0,
        damage: float = 1.0,
        fire_rate: float = 1.0,
        clip: Optional[int] = None,
        reserve: Optional[int] = None,
        reload_time: Optional[float] = None,
        recoil: float = 1.0,
        spread: float = 1.0,
        speed: Optional[float] = None,
        price: int = 0,
        reload_sound: Optional[str] = None,
        deploy_sound: Optional[str] = None,
    ) -> None: ...

    def on_shot(self, func: _F) -> _F:
        """``func(player)`` after every shot. Permission ``entities``."""
        ...

    def on_hit(self, func: _F) -> _F:
        """``func(player, victim, damage, hit_group)`` for every player it hurts."""
        ...


class _CarriedOrCustom:
    """``Weapon.custom(...)`` makes a weapon; on a carried weapon ``custom`` is its id."""

    @overload
    def __get__(self, weapon: None, owner: type) -> Callable[..., CustomWeapon]: ...
    @overload
    def __get__(self, weapon: "Weapon", owner: type) -> Optional[str]: ...


class Menu:
    """Host-managed paginated GoldSrc menu (`1..7`, `8. Back`, `9. More`, `0. Exit`)."""

    title: str
    per_page: int
    allow_exit: bool
    id: Optional[int]

    def __init__(
        self,
        title: str,
        callback: Optional[Callable[..., Any]] = None,
        *,
        per_page: int = 7,
        allow_exit: bool = True,
        back_label: Optional[str] = None,
        next_label: Optional[str] = None,
        exit_label: Optional[str] = None,
        number_color: str = "\\r",
        items: Optional[Sequence[Union[str, Tuple[str, str], Tuple[str, str, bool]]]] = None,
    ) -> None: ...

    def add_item(self, label: str, info: str = "", enabled: bool = True) -> "Menu": ...
    def add_blank(self) -> "Menu": ...
    def add_text(self, label: str) -> "Menu": ...
    def set_labels(
        self,
        *,
        back: Optional[str] = None,
        next: Optional[str] = None,
        exit: Optional[str] = None,
    ) -> "Menu": ...
    def show(self, player: Union["Player", int], page: int = 0, time: int = -1) -> int: ...
    def display(self, player: Union["Player", int], page: int = 0, time: int = -1) -> int: ...
    def destroy(self) -> None: ...


class HostageInfo:
    """What the game knows of a hostage. Times are server times."""

    # The number in the map, from 1.
    number: int
    # Whom it follows.
    leader: Optional[Union["Player", "Entity"]]
    last_use: float
    # Before this time a player cannot use it.
    next_use: float


class ArmouryInfo:
    """What an ``armoury_entity`` of the map gives, and how many there are of it."""

    item: int
    count: int


class BoxWeapon:
    """The first weapon in a ``weaponbox``."""

    id: int
    clip: int


class ItemInfo:
    """A weapon or a piece of equipment, as the game has it."""

    # The number, ``WeaponId`` for a weapon.
    id: int
    # The class of its entity; empty for night vision and ammo.
    name: str
    # The names of the buy command; empty for what is not sold.
    alias: str
    other_alias: str
    # "pistol", "grenade", "smg", "shotgun", "machinegun", "rifle", "sniper", "knife", "c4",
    # "shield" or "equipment".
    kind: str
    # What follows is 0 for what is no gun.
    price: int
    clip_price: int
    # Rounds that come with one bought clip.
    clip_bought: int
    clip: int
    # The most rounds a player carries for it.
    reserve: int
    # The name of its ammo, "762Nato".
    ammo: str
    # Where it stands in the list of the HUD.
    slot: int
    position: int
    weight: int
    flags: int


class PluginInfo:
    """A plugin of the server, in any language."""

    # The id, or the file name of an AMX Mod X plugin.
    id: str
    title: str
    version: str
    # "python", "rust", "c++", "go" or "amxx".
    language: str
    # "running", "paused", "stopped" or "error".
    status: str
    # The names of the cvars it made; ``mod.get_cvar`` says more about them.
    cvars: List[str]


class OpenMenu:
    """The menu a player looks at."""

    # The id of the plugin that shows it, the file name of an AMX Mod X plugin, or ``None`` for a
    # menu of the game.
    plugin: Optional[str]
    # Of a menu of the game it is "team", "class", "buy", "buy_pistol", "buy_shotgun", "buy_smg",
    # "buy_rifle", "buy_machinegun", "buy_item", "buy_window", "radio1", "radio2" or "radio3".
    title: str
    page: int


# One class per topic and kind of object, so that each topic is in one place; `Mod`, `Player` and
# `Entity` are made of them.

class Cvar:
    """One cvar of the server. Reading its value costs no call: it comes from the copy the callback
    has. While the plugin is loaded the value is the default given to ``register_cvar``."""

    name: str
    value: str
    float: "builtins.float"
    int: "builtins.int"
    bool: "builtins.bool"
    default: str
    description: str
    flags: "builtins.int"
    min: Optional["builtins.float"]
    max: Optional["builtins.float"]

    def set(self, value: Any) -> None: ...
    def set_bounds(
        self, min: Optional["builtins.float"] = None, max: Optional["builtins.float"] = None
    ) -> None: ...
    def set_flags(self, flags: "builtins.int") -> "builtins.bool":
        """Replaces the flags; ``False`` for a cvar whose flags no plugin may change."""
        ...
    def add_flags(self, flags: "builtins.int") -> "builtins.bool": ...
    def remove_flags(self, flags: "builtins.int") -> "builtins.bool": ...
    def on_change(self, func: Callable[[str, str, str], Any]) -> "builtins.int":
        """``func(name, old, new)`` whenever the value is another one. Permission ``cvars``."""
        ...
    def off_change(self, watch: "builtins.int") -> "builtins.bool": ...


class Trace:
    """What a trace hit."""

    fraction: float
    """How far it came: 1.0 is the whole way."""
    end: Vec3
    normal: Vec3
    entity: Optional["Entity"]
    """The world is the entity 0."""
    hitgroup: int
    all_solid: bool
    start_solid: bool


class _ModEntities:
    def create_entity(self, classname: str) -> Optional["Entity"]:
        """``None`` if another plugin forbids it. While the plugin is loaded it is made when the
        map starts, and the answer is ``None``, too."""
        ...
    def entities_in_sphere(
        self, origin: Vec3, radius: float, classname: Optional[str] = None
    ) -> list["Entity"]: ...
    def set_entities(
        self, fields: Sequence[str], rows: Sequence[Sequence[Any]]
    ) -> list["Entity"]:
        """Sets the same fields of many entities at once, much cheaper than one after another:
        ``mod.set_entities(["origin", "velocity"], [(e, origin, velocity), ...])``. Gives back the
        entities that are not there any more."""
        ...
    def trace_line(
        self,
        start: Vec3,
        end: Vec3,
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> Trace:
        """``ignore``: 0 nothing, 1 players and everything else that is no brush, 2 like the
        flight of a missile. ``skip`` is left out."""
        ...
    def trace_hull(
        self,
        start: Vec3,
        end: Vec3,
        hull: int,
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> Trace:
        """``hull``: 0 a point, 1 a standing player, 2 a large monster, 3 a crouched player."""
        ...
    def trace_lines(
        self,
        lines: Sequence[tuple[Vec3, Vec3]],
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> list[Trace]:
        """Many lines of start and end at once, much cheaper than one after another."""
    def let_hit(
        self,
        parts: Optional[Sequence[int]] = None,
        attacker: Optional[Union["Player", int]] = None,
        target: Optional[Union["Player", int]] = None,
    ) -> None:
        """Lets shots hit only these hit groups: 0 the rest, 1 head, 2 chest, 3 stomach, 4 left arm,
        5 right arm, 6 left leg, 7 right leg. ``None`` is every part, and without an attacker or a
        target it goes for everybody, also for who joins later. The rules of a player end when
        they leave, and all of them with the map and the plugin. The last rule of a plugin that
        fits counts, and a shot hits what the rules of every plugin allow. A shot that meets a
        closed part ends there."""
    def radius_damage(
        self,
        origin: Vec3,
        damage: float,
        radius: float,
        attacker: Optional[Union["Entity", "Player", int]] = None,
        inflictor: Optional[Union["Entity", "Player", int]] = None,
        bits: int = 64,
    ) -> None:
        """Hurts all within ``radius`` as a grenade does: less far away, through walls, not in or
        out of water. ``inflictor`` is the thing that hits, without it the attacker; ``bits`` the
        kind of damage, a sum of the ``DMG_`` numbers."""
        ...
    def contents_at(self, places: Sequence[Vec3]) -> list[int]:
        """What is in each of these places, as the numbers ``CONTENTS_*``: -1 is air, -2 solid, -3
        water, -4 slime, -5 lava, -6 the sky."""
        ...
    def redirect_bullet(self, start: Vec3, direction: Vec3) -> None:
        """In the hook ``bullet``: the bullet does not hit, it goes on from another place in this
        direction with the distance it has left. The hook comes again for what it hits there, 8
        times at most."""
        ...


class Moment:
    """What the clock and the calendar of the server show."""

    unix: int
    """Seconds since 1970."""
    year: int
    month: int
    day: int
    hour: int
    minute: int
    second: int
    weekday: int
    """From 0 for Sunday."""
    yearday: int
    """From 1."""


class _ModClock:
    def now(self, at: Optional[int] = None) -> Moment:
        """The date and the time of the server, or another time in seconds since 1970."""
        ...
    def format_time(self, format: str, at: Optional[int] = None) -> str:
        """By the letters of C's ``strftime``: ``"%Y-%m-%d %H:%M"``."""
        ...
    def parse_time(self, text: str, format: str) -> Optional[int]:
        """The seconds since 1970 that the text says; what it does not say is as now. ``None`` if
        it is no such time."""
        ...


class Vault:
    """Values with a name that know how old they are (`from cs16 import Vault`, permission
    ``storage``). A vault is there from the first use on, for all plugins, those of AMX Mod X too
    (``nvault``), and outlives the server."""

    def __init__(self, name: str) -> None: ...
    def get(self, key: str, default: Any = None) -> Any: ...
    def set(self, key: str, value: str, keep: bool = False) -> None:
        """Writes a value with the time of now. With ``keep`` it has no time, and ``prune`` leaves
        it."""
        ...
    def remove(self, key: str) -> bool:
        """False if it was not there."""
        ...
    def keys(self) -> list[str]:
        """The names of the values in their order, at most 4096."""
        ...
    def written(self, key: str) -> Optional[int]:
        """When the value was written, in seconds since 1970, and 0 if it has no time."""
        ...
    def touch(self, key: str, at: Optional[int] = None) -> bool:
        """Gives a value the time of now, or another. False if it is not there."""
        ...
    def prune(self, before: int) -> int:
        """Removes the values written before a time, in seconds since 1970. How many there were."""
        ...


class Stats:
    """What a player did."""

    kills: int
    deaths: int
    headshots: int
    teamkills: int
    """Kills of the own team."""
    shots: int
    hits: int
    damage: int
    body: list[int]
    """Hits by place: anywhere, head, chest, stomach, left arm, right arm, left leg, right leg."""
    weapon: int
    """The weapon asked for, or the one used last; 0 for none."""


class _ModFiles:
    def precache_model(self, file: str) -> None:
        """A model (``models/x.mdl``) or sprite for the players to download. Only while the plugin
        is loaded. A file the server does not have is left out with a line in the log."""
        ...
    def precache_generic(self, file: str) -> None:
        """Any other file for the players to download."""
        ...

    # Text files in the folder data/plugins/<id>/ of the plugin (permission ``files``). A path is
    # below that folder, with / between its parts.
    def read_file(self, path: str) -> Optional[str]:
        """``None`` if there is no such file."""
        ...
    def write_file(self, path: str, text: str, append: bool = False) -> None:
        """Puts the text in the place of what is in the file, or behind it. Makes the folders of
        the path."""
        ...
    # Files of numbers, all with the small end first. The kinds are "u8", "i8", "u16", "i16", "u32",
    # "i32" and "f32".
    def read_binary(
        self, path: str, kind: str = "u8", at: int = 0, count: Optional[int] = None
    ) -> Optional["builtins.list[Union[int, float]]"]:
        """The numbers from the byte ``at`` on, fewer than ``count`` at the end of the file and at
        most 65536 at once. ``None`` if there is no such file."""
        ...
    def write_binary(
        self,
        path: str,
        numbers: Sequence[Union[int, float]],
        kind: str = "u8",
        append: bool = False,
    ) -> None:
        """Puts the numbers in the place of what is in the file, or behind it. ``ValueError`` for
        one that does not fit."""
        ...
    def read_game_binary(
        self, path: str, kind: str = "u8", at: int = 0, count: Optional[int] = None
    ) -> Optional["builtins.list[Union[int, float]]"]:
        """As ``read_binary``, for a file of the game (permission ``game_files``)."""
        ...
    def delete_file(self, path: str) -> bool:
        """A file or an empty folder. False if it was not there."""
        ...
    def rename_file(self, path: str, to: str) -> bool:
        """A file that has the new name is replaced. False if there was no such file."""
        ...
    def list_files(self, folder: Optional[str] = None) -> Optional[list[str]]:
        """The names in a folder in their order, those of folders with a ``/`` behind. Without a
        name it is the folder of the plugin. ``None`` if there is no such folder."""
        ...
    def file_info(self, path: str) -> Optional[tuple[int, int]]:
        """The bytes of a file and when it was written, in seconds since 1970."""
        ...

    # Files of the game folder, and of ``valve`` for what is not there (permission
    # ``game_files``), to read only: maps, lists, sprites, ``.ini`` and ``.txt``. Configuration
    # (``.cfg``, ``.rc``), logs and what may hold passwords are refused.
    def read_game_file(self, path: str) -> Optional[str]:
        """The text of ``maps/de_dust2.txt``; ``None`` if there is no such file."""
        ...
    def list_game_files(self, folder: Optional[str] = None) -> Optional[list[str]]:
        """The names in a folder like ``maps`` that can be read, those of folders with a ``/``
        behind. ``None`` if there is no such folder."""
        ...
    def game_file_info(self, path: str) -> Optional[tuple[int, int]]:
        """The bytes of a file and when it was written; ``None`` if it is not there."""
        ...


    # Hashes in hexadecimal digits. The kinds are ``crc32``, ``md5``, ``sha1``, ``sha256``,
    # ``sha3_224`` to ``sha3_512`` and ``keccak_224`` to ``keccak_512``.
    def hash(self, text: str, kind: str = "sha256") -> str: ...
    def hash_file(self, path: str, kind: str = "sha256") -> Optional[str]:
        """Of a file in the folder of the plugin (permission ``files``); ``None`` without it."""
        ...
    def hash_game_file(self, path: str, kind: str = "sha256") -> Optional[str]:
        """Of a file of the game (permission ``game_files``) of at most 64 MB."""
        ...

    def log_event(self, text: str) -> None:
        """A line in the log of the server, with its date and time."""
        ...


class _ModClients:
    def add_admin(
        self, auth: str, access: str, password: str = "", account: str = ""
    ) -> None:
        """An admin as a line of ``users.ini``; takes effect when the player comes.
        Permission ``admins``."""
        ...

    def flush_admins(self) -> None:
        """Takes every admin off the list, the ones of the server's files too."""
        ...

    def client_cmd(self, player: Optional["Player"], text: str) -> None:
        """The client runs ``text`` in its console; ``None`` is everybody. Permission
        ``client_cmd``."""
        ...

    def knives_given(self) -> "builtins.bool":
        """Whether players get a knife when they spawn."""
        ...

    def give_knives(self, yes: "builtins.bool") -> None:
        """It holds until the map changes."""
        ...

    def item(self, item: Union["builtins.int", str]) -> Optional[ItemInfo]:
        """By its number or its name: ``ak47``, ``weapon_ak47``, ``cv47``, ``item_kevlar``,
        ``vest``. None if the game has no such item."""
        ...

    def plugins(self) -> "builtins.list[PluginInfo]":
        """In the order they were loaded, those of AMX Mod X last. The functions of one are in
        ``Plugin(id)``."""
        ...

    def commands(self) -> "builtins.list[builtins.list[Any]]":
        """``[name, description, flags, console, plugin]`` of every plugin command."""
        ...

    def find_target(
        self, admin: Optional["Player"], word: str, flags: "builtins.int" = 1
    ) -> Optional["Player"]:
        """The one player ``word`` means, as AMX Mod X's ``cmd_target``: 1 obey immunity, 2 the
        admin may be meant, 4 only the living, 8 no bots. The admin reads why there is none."""
        ...

    def show_activity(self, admin: Optional["Player"], text: str) -> None:
        """Tells the players what an admin did, as ``amx_show_activity`` says."""
        ...


class _ModCvars:
    def register_cvar(
        self,
        name: str,
        default: Any = "",
        description: str = "",
        min: Optional[float] = None,
        max: Optional[float] = None,
        flags: int = 0,
    ) -> "Cvar":
        """Makes a cvar; one that is there keeps its value. A value set outside ``min`` and ``max``
        becomes the limit, whoever sets it. ``flags`` are ``FCVAR_*`` numbers. Works while the
        plugin is loaded."""
        ...
    def get_cvar(self, name: str) -> Optional["Cvar"]:
        """The cvar of this name, or ``None``."""
        ...


class _ModMap:
    def set_map_key(self, key: str, value: Optional[str]) -> None:
        """Changes, adds or, with ``None``, takes away a key of the entity in the hook
        ``map_key_values``, before it is made. ``ev.keys`` has them all."""
        ...
    def set_lights(self, pattern: Optional[str], style: int = 0) -> None:
        """The light of the map from ``a``, dark, to ``z``, bright, one letter for a tenth of a
        second. ``None`` gives the map its own back. Lamps can have their own ``style``, 1 to
        63."""
        ...


class _ModMessages:
    def send_message(
        self,
        name: str,
        values: Sequence[object] = (),
        to: Union["Player", Sequence["Player"], Vec3, None] = None,
        reliable: bool = True,
        heard: bool = False,
        hooks: bool = False,
    ) -> None:
        """Sends a message of the game by its name, or one of the engine: ``temp_entity``,
        ``weapon_anim``, ``room_type``, ``intermission``.

        ``values``: numbers, texts, a place for its three coordinates, the name of a precached model
        for its number. ``to``: a player, several, a place for everybody who can see it (with
        ``heard`` hear it), or nothing for everybody. ``hooks``: other plugins hear of it as if the
        game had sent it. What the original client could not read is a ``ValueError``."""
        ...
    def set_message_value(self, index: int, value: Union[int, float, str]) -> None:
        """Changes a value of the message in the hook ``user_message``, before it is sent."""
        ...


class Place:
    """A named place of the map, see `mod.places`. A box has `min` and `max`; a point, a spawn and a
    model have `at` and `yaw`."""

    id: int
    kind: str
    """`"box"`, `"point"`, `"spawn"` or `"model"`."""
    name: str
    note: str
    """What it is for, in the words of who made it; may be empty."""
    min: Vec3
    max: Vec3
    at: Vec3
    yaw: float
    team: str
    """Of a spawn: `"t"`, `"ct"`, or `""` for both."""
    model: str
    """Of a model: its file."""


class CallTime:
    """The calls of one plugin for one reason in the last whole second, see `mod.call_times`."""

    plugin: str
    what: str
    """The name of the hook, `timer`, `command`, `menu`, `callback`; of an AMXX plugin the public
    function."""
    calls: int
    ms: float
    """Milliseconds for each frame, without what other plugins did meanwhile."""
    worst: float
    """Milliseconds of the longest call."""


class Test:
    """The `t` of a function `test_something(t)`, which `cs-server --test-plugin FILE` runs. Every
    test has a server of its own. `player` is what `t.player` gave; it has the original client."""

    def player(self, name: str = "Tester", team: str = "ct", admin: bool = False) -> "Player":
        """Lets a player join: team "t", "ct" or "spectator"; `admin` gives every flag. Goes on
        when the player can move."""
        ...
    def bot(self, team: str = "") -> "Player":
        """Lets a bot join: team "t" or "ct"."""
        ...
    def wait(self, seconds: float) -> None:
        """Lets the server run for seconds of game time, which take far less real time."""
        ...
    def wait_until(self, func: Callable[[], Any], seconds: float = 5) -> Any:
        """Waits until `func()` is true and gives what it gave; an error after `seconds`."""
        ...
    def say(self, player: "Player", text: str) -> None:
        """The player writes a line in the chat. This and the next three forget what the player
        was told before."""
        ...
    def command(self, player: "Player", line: str) -> None:
        """The player types a line in the console."""
        ...
    def choose(self, player: "Player", number: int) -> None:
        """The player presses 0 to 9 in a menu."""
        ...
    def press(self, player: "Player", keys: str, seconds: float = 0.1) -> None:
        """The player holds keys: "attack", "attack2", "jump", "duck", "use", "reload",
        "forward", "back", "left", "right", or several with a space between them."""
        ...
    def look_at(self, player: "Player", target: Union[Vec3, "Entity", "Player"]) -> None:
        """The player turns to a place, an entity or another player."""
        ...
    def expect(self, player: "Player", text: str, seconds: float = 2) -> str:
        """The first line with `text` that the player is told: chat, menu, HUD, console. When none
        comes in time the test fails and shows what the player was told."""
        ...
    def saw(self, player: "Player", text: str) -> bool:
        """Whether the player was told `text` already; does not wait."""
        ...
    def texts(self, player: "Player") -> list[str]:
        """Everything the player was told."""
        ...
    def clear(self, player: "Player") -> None:
        """Forgets what the player was told."""
        ...
    def console(self, line: str) -> str:
        """Types a line in the console of the server and gives the answer."""
        ...
    def new_round(self) -> None:
        """Starts the match anew, as `sv_restartround 1` does: the first round, money and scores
        as at the beginning."""
        ...
    def change_map(self, name: str) -> None: ...


class _ModLooking:
    def trace_texture(
        self, start: Vec3, end: Vec3, entity: Optional["Entity"] = None
    ) -> Optional[str]:
        """The texture that the line from `start` to `end` meets, as the map calls it: of the
        world, or of `entity` if that has a brush model. Needs `traces`."""
        ...
    def call_times(self) -> Optional[list[CallTime]]:
        """How long the plugins take, the most expensive call first. The server measures from the
        first question on, so the answer is `None` for a second, and stops 5 seconds after the
        last one. Needs `entities`."""
        ...


class _ModPlaces:
    def places(self, name: Optional[str] = None, kind: Optional[str] = None) -> list[Place]:
        """The places of the map that `configs/places/<map>.toml` names, in the order of the file:
        those with this name, of this kind, or all."""
    def place(self, id: int) -> Optional[Place]:
        """The place with this number, as long as there is one."""
    def places_near(
        self,
        point: Vec3,
        count: int = 1,
        radius: Optional[float] = None,
        name: Optional[str] = None,
        kind: Optional[str] = None,
    ) -> list[Place]:
        """At most `count` places, the nearest first. A box that the point is in has the distance
        0."""
    def place_in_view(self, player: "Player") -> Optional[Place]:
        """The place that a player looks at: the closest to the line of sight, one in sight before
        one behind a wall. Needs `traces`."""
    def add_place(
        self,
        kind: str,
        name: str,
        at: Vec3,
        to: Optional[Vec3] = None,
        yaw: float = 0.0,
        what: str = "",
    ) -> int:
        """Makes a place and gives its `id`. `to`: the other corner of a box. `what`: the team of a
        spawn or the file of a model. Needs the permission `files`, as everything that changes
        places."""
    def change_place(
        self,
        id: int,
        kind: str,
        name: str,
        at: Vec3,
        to: Optional[Vec3] = None,
        yaw: float = 0.0,
        what: str = "",
    ) -> None:
        """Puts something else under the number of a place. The note stays."""
    def note_place(self, id: int, note: str) -> None:
        """Writes down what a place is for: at most 96 characters."""
    def remove_place(self, id: int) -> bool: ...
    def save_places(self) -> str:
        """Writes the file of the map and gives its name."""
    def unsaved_places(self) -> bool: ...
    def places_revision(self) -> int:
        """Another number after every change of a place, so that a plugin need not compare them."""


class Round:
    """The round being played. Reading asks the server."""

    time_left: float
    """Seconds left on the round clock."""
    freeze: bool
    number: int
    ct_score: int
    t_score: int
    winner: Optional[int]
    """1 terrorists, 2 counter-terrorists, 0 draw; ``None`` while the round is played."""
    bomb: Optional[str]
    """``carried``, ``dropped``, ``planted``, ``defused``, ``exploded`` or ``None``."""


class _ModRound:
    round: Round
    time_left: int
    """Seconds until ``mp_timelimit`` ends the map; 0 without a limit."""
    objectives: int
    """What the map has to do: 1 bomb, 2 hostages, 4 VIP, 8 escape."""


class _ModWeapons:
    def bomb(self) -> Optional["Entity"]:
        """The planted bomb."""
        ...


class Prop:
    """A kind of thing in the world. While the plugin is loaded."""

    def __init__(
        self,
        model: str,
        solid: bool = False,
        falls: bool = False,
        size: Optional[Sequence[float]] = None,
        animation: Union[str, int, None] = None,
        keep: bool = False,
        name: Optional[str] = None,
    ) -> None:
        """``falls``: it drops to the ground. ``keep``: it stays when a round starts."""
        ...
    def on_touch(self, func: _F) -> _F:
        """Decorator: the function gets the player and the entity."""
        ...
    def on_use(self, func: _F) -> _F:
        """The key E: the function gets the player and the entity."""
        ...
    def on_arrive(self, func: _F) -> _F:
        """At the end of ``move``: the function gets the entity."""
        ...
    def add(self, at: Sequence[float], yaw: float = 0.0) -> "Entity":
        """Puts one into the world."""
        ...
    def all(self) -> list["Entity"]: ...
    def clear(self) -> None: ...
    def animate(
        self, entity: "Entity", animation: Union[str, int], speed: float = 1.0
    ) -> None: ...
    def move(
        self,
        entity: "Entity",
        points: Sequence[Sequence[float]],
        seconds: float,
        loop: bool = False,
        turn: bool = True,
    ) -> None:
        """Along a curve from where it is through these places. ``loop``: again and again.
        ``turn``: it looks where it goes."""
        ...
    def stop(self, entity: "Entity") -> bool:
        """False when it did not move."""
        ...


class Shop:
    """A menu of things with prices, which ``command`` opens."""

    def __init__(
        self,
        title: str = "Shop",
        command: str = "/shop",
        currency: Optional[Tuple[PlayerData, str]] = None,
        dead: bool = False,
    ) -> None:
        """``currency``: a whole number in PlayerData instead of the money of the game.
        ``dead``: the dead may buy, too."""
        ...
    def item(
        self,
        name: str,
        price: int,
        func: Optional[Callable[["Player"], Any]] = None,
        per_round: int = 0,
        per_map: int = 0,
        team: Optional[str] = None,
        access: Optional[str] = None,
        player_class: Optional["PlayerClass"] = None,
    ) -> Any:
        """Decorator: the function hands it out. ``False`` or a text for the player gives the
        price back."""
        ...
    def show(self, player: Union["Player", int]) -> None: ...
    def buy(self, player: Union["Player", int], name: str) -> None:
        """As if the player had chosen it in the menu, with the next frame."""
        ...


class PlayerClass:
    """What a player can take and do. What is left out is as in the game."""

    def __init__(
        self,
        name: str,
        health: Optional[float] = None,
        armor: Optional[int] = None,
        speed: Optional[float] = None,
        gravity: Optional[float] = None,
        model: Optional[str] = None,
        glow: Optional[Rgb] = None,
        knife_damage: Optional[float] = None,
        weapons: Optional[Sequence[str]] = None,
        keep: bool = True,
        menu: Optional[str] = None,
        team: Optional[str] = None,
        access: Optional[str] = None,
        knife: Optional[str] = None,
        voice: Optional[float] = None,
    ) -> None:
        """``model``: a folder in models/player, or ``"zombie"``, the server's own zombie, with
        claws. ``weapons``: those they may have besides the knife, like ``["ak47"]``. ``keep``:
        it is still theirs in the next life. ``menu``: a command for the chat. ``knife``: the
        file of the knife as the player sees it. ``voice``: the pitch of their cries, 100 is
        usual; with less they groan, too. Without it 60 for ``model="zombie"`` and 100 for all
        others."""
        ...
    def on_begin(self, func: _F) -> _F:
        """Decorator: a player becomes one of them."""
        ...
    def on_end(self, func: _F) -> _F: ...
    def on_spawn(self, func: _F) -> _F: ...
    def ability(
        self,
        name: str,
        func: Optional[Callable[["Player"], Any]] = None,
        key: str = "use",
        cooldown: float = 0.0,
    ) -> Any:
        """Decorator: what they can do with a key: ``"use"``, ``"reload"``, ``"attack2"`` or
        ``"duck"``. When it gives back ``False``, there is no need to wait for the next time."""
        ...
    def give(self, player: Union["Player", int]) -> None:
        """Makes the player one of them, at once."""
        ...
    def take(self, player: Union["Player", int]) -> bool:
        """As in the game again. False when they were not one of them."""
        ...
    def has(self, player: Union["Player", int]) -> bool: ...
    def players(self) -> list["Player"]: ...
    def show(self, player: Union["Player", int]) -> None:
        """Opens the menu that the class is in."""
        ...


class GameMode:
    """Sides, a countdown, who wins and what happens to the dead. One mode runs at a time."""

    def __init__(
        self,
        name: str,
        countdown: float = 10.0,
        time_wins: Optional[str] = None,
        respawn: float = 0.0,
        respawn_as: Optional[str] = None,
        infect: bool = False,
        last_side_wins: bool = True,
        auto: bool = False,
        round_ends: bool = False,
    ) -> None:
        """``time_wins``: the side that wins when the time is over. ``respawn``: seconds until the
        dead come back. ``infect``: whom a side with ``first`` would kill joins it. ``auto``: it
        starts with every map. ``round_ends``: the game ends rounds as usual, too."""
        ...
    def side(
        self,
        name: str,
        player_class: Optional[PlayerClass] = None,
        team: Optional[str] = None,
        first: float = 0,
        text: Optional[str] = None,
        sound: Optional[str] = None,
    ) -> None:
        """While the plugin is loaded. ``first``: how many begin on it, or which part below 1.
        ``text`` and ``sound``: when it wins."""
        ...
    def on_round(self, func: _F) -> _F: ...
    def on_countdown(self, func: _F) -> _F:
        """The function gets the seconds that are left."""
        ...
    def on_begin(self, func: _F) -> _F:
        """The sides are made."""
        ...
    def on_infect(self, func: _F) -> _F:
        """The function gets the player and who did it."""
        ...
    def on_end(self, func: _F) -> _F:
        """The function gets the side that has won, or None."""
        ...
    def start(self) -> None:
        """With a new round. An error when another mode runs."""
        ...
    def stop(self) -> bool:
        """The game has its rounds back. False when the mode did not run."""
        ...
    def running(self) -> bool: ...
    def win(
        self,
        side: Optional[str] = None,
        text: Optional[str] = None,
        sound: Optional[str] = None,
    ) -> bool:
        """Ends the round; without a side it is a draw. False when it is over already
        or another plugin does not let it end."""
        ...
    def put(self, player: Union["Player", int], side: str) -> None: ...
    def side_of(self, player: Union["Player", int]) -> Optional[str]: ...
    def players(self, side: Optional[str] = None) -> list["Player"]:
        """The living ones."""
        ...


class Camera:
    """A player sees the map from a place that flies along a curve."""

    def __init__(self, name: str = "camera") -> None: ...
    def on_end(self, func: _F) -> _F:
        """Decorator: the way is over; the function gets the player."""
        ...
    def fly(
        self,
        player: Union["Player", int],
        points: Sequence[Sequence[float]],
        seconds: float,
        look_at: Union[Sequence[float], "Entity", None] = None,
        loop: bool = False,
    ) -> bool:
        """With one place it stays there. Without ``look_at`` it looks where it flies."""
        ...
    def stop(self, player: Union["Player", int]) -> bool:
        """They have their own view again. False when this camera did not fly."""
        ...


class _PlayerEntities:
    entity: "Entity"
    """The entity of the player, with all its fields."""


class _PlayerClients:
    def client_cmd(self, text: str) -> None:
        """The client runs ``text`` in its console. Permission ``client_cmd``."""
        ...

    def run_command(
        self, name: str, arg1: Optional[str] = None, arg2: Optional[str] = None
    ) -> None:
        """The game takes it as sent by this player; other plugins do not hear of it.
        Permission ``client_cmd``."""
        ...

    def has_access(self, flags: "builtins.int") -> bool:
        """Whether the player has one of ``flags``; who has not is told so."""
        ...


class _PlayerCvars:
    def query_cvar(self, name: str, func: Callable[["Player", str, str], Any]) -> None:
        """``func(player, name, value)`` when the client has told what ``name`` is set to.
        Permission ``client_cmd``."""
        ...


class _PlayerFiles: ...


class _PlayerMessages: ...


class _PlayerRound: ...


class Weapon:
    """One weapon a player carries. Reading asks the server."""

    id: int
    clip: int
    reserve: int
    silenced: bool
    burst: bool
    entity_number: int
    """The number AMX Mod X plugins know it by; not an ``Entity``."""
    custom: _CarriedOrCustom
    """On a carried weapon the id of the plugin's weapon, ``None`` for one of the game.
    ``Weapon.custom(id, base, name, ...)`` makes one: the arguments of ``CustomWeapon``."""


class _PlayerWeapons:
    def buy_custom_weapon(self, id: str) -> bool:
        """Takes the price and gives the weapon; ``False`` for the dead and without the money."""
        ...

    def weapon(self, id: Optional["builtins.int"] = None) -> Optional[Weapon]:
        """The carried weapon with this ``CSW_*`` number, or the one in the hands."""
        ...
    def hold_fire(self, seconds: "builtins.float") -> None:
        """The weapon in the hands does nothing for so long, on the server and in what the client of
        the player foresees. 0 ends it."""
        ...


class _PlayerBots:
    """Orders for bots; for a human they are a ``ValueError``.

    Under every order a bot still shoots at the enemies it sees. An order ends with ``bot_free``,
    with the bot's death, with the round, and when the player it is about is dead or gone.
    ``False``: the bot cannot, for it is dead or no way leads there.
    """

    bot_task: Optional[str]
    """What the bot is doing; ``None`` for a human. With an order ``go``, ``hold``, ``attack``,
    ``follow``; without ``idle``, ``hunt``, ``fight``, ``blind``, ``search``, ``move``, ``fetch``,
    ``plant``, ``defuse``, ``guard``, ``escape``, ``rescue``, ``escort``, ``cover``, ``ambush``,
    ``dead``."""

    def bot_go(self, pos: Vec3) -> bool:
        """Goes there and stays."""
        ...
    def bot_hold(self, pos: Optional[Vec3] = None) -> bool:
        """Watches from there, or from where it is; no noise lures it away."""
        ...
    def bot_attack(self, target: "Player") -> bool:
        """Goes after this player of the other team until they are dead."""
        ...
    def bot_follow(self, leader: "Player") -> bool: ...
    def bot_free(self) -> bool:
        """The bot thinks for itself again; whether it had an order."""
        ...
    def bot_buy(self, item: str) -> bool:
        """Buys by the name of a buy command (``"ak47"``, ``"vesthelm"``), with the bot's money and
        in its buy zone; the bot buys nothing itself this round. Whether it paid."""
        ...


class Task:
    """A function that waits (`Scheduler`)."""

    def cancel(self) -> bool:
        """``False`` when it has ended already."""
        ...
    def change(self, seconds: float) -> bool:
        """It runs after this time, and from then on in this distance."""
        ...
    def exists(self) -> bool: ...
    def left(self) -> Optional[float]:
        """The seconds until it runs next."""
        ...


class Plugin:
    """The functions of another plugin, in any language (`from cs16 import Plugin`):
    ``physics = Plugin("physics")``, then ``physics.box((0, 0, 100), 32)`` calls the function
    ``physics.box`` that it has exported. Needs the permission ``rpc``. A place is a tuple of three
    numbers, a player or entity arrives as its number. A name that no plugin has is an
    ``AttributeError``."""

    def __init__(self, name: str) -> None: ...
    def __getattr__(self, name: str) -> Callable[..., Any]: ...


class Scheduler:
    """Functions that run later (`from cs16 import Scheduler`). Without ``func`` the calls are
    decorators. ``player``: the function gets them, and the task ends when they leave. ``name``: a
    new task takes the place of the old one with its name. ``keep``: it goes on after a map change
    with the time that was left."""

    def after(
        self,
        seconds: float,
        func: Optional[Callable[..., Any]] = None,
        player: Optional[Union["Player", int]] = None,
        name: Optional[str] = None,
        keep: bool = False,
    ) -> Any: ...
    def every(
        self,
        seconds: float,
        func: Optional[Callable[..., Any]] = None,
        times: int = 0,
        player: Optional[Union["Player", int]] = None,
        name: Optional[str] = None,
        keep: bool = False,
    ) -> Any:
        """``times`` 0 is without end."""
        ...
    def next_frame(
        self,
        func: Optional[Callable[..., Any]] = None,
        player: Optional[Union["Player", int]] = None,
    ) -> Any: ...
    def cancel(self, task: Union[Task, str]) -> bool: ...
    def change(self, task: Union[Task, str], seconds: float) -> bool: ...
    def exists(self, task: Union[Task, str]) -> bool: ...
    def left(self, task: Union[Task, str]) -> Optional[float]: ...


class Rewind:
    """The last seconds of the game (`from cs16 import Rewind`). The server keeps ``seconds`` of
    them, at most 60, from the moment a plugin makes one of these."""

    def __init__(self, seconds: float = 30) -> None: ...
    def back(self, seconds: float, speed: float = 1) -> Optional[float]:
        """Everybody sees the game run backwards, ``speed`` seconds in each (0.1 to 8), then it
        goes on from there. Gives how far it goes back, up to half a second more than asked, or
        ``None`` when it cannot: there is no past yet, or it is on its way back already."""
        ...
    def left(self) -> Optional[float]:
        """The seconds that are left on the way back; ``None`` when the game runs forwards."""
        ...
    def kept(self) -> float:
        """How far the game could go back now. A new round and a new map start from 0."""
        ...
    def stop(self) -> bool:
        """The way back ends here, and the game goes on."""
        ...
    def watch(
        self,
        player: Union["Player", int],
        through: Union["Player", int],
        seconds: float,
        ago: Optional[float] = None,
        speed: float = 1,
    ) -> bool:
        """Shows ``player``, who should be dead or a spectator, ``seconds`` of the past through the
        eyes of ``through``, beginning ``ago`` seconds before now; without ``ago`` they end now.
        Attack, jump and a respawn end it. ``False`` for a bot and when nothing is kept."""
        ...
    def watching(self, player: Union["Player", int]) -> Optional[float]:
        """The seconds ``player`` will still see; ``None`` for one who sees the present."""
        ...
    def unwatch(self, player: Union["Player", int]) -> bool: ...


class PlayerData:
    """Values for each player: ``data = PlayerData(points=0)``, then ``data[player].points += 10``.
    The defaults give the kinds. With a name every plugin can open them:
    ``PlayerData("bank", money=100)``."""

    def __init__(self, name: str = ..., /, **fields: Union[int, float, str, bool]) -> None: ...
    def __getitem__(self, player: Union["Player", int]) -> Any: ...
    def get(self, player: Union["Player", int], field: str) -> Union[int, float, str]: ...
    def set(
        self,
        player: Union["Player", int],
        field: str,
        value: Union[int, float, str, bool],
    ) -> None: ...
    def add(
        self, player: Union["Player", int], field: str, amount: Union[int, float]
    ) -> Union[int, float]:
        """Adds and gives the new value."""
        ...
    def saved(self, player: Union["Player", int]) -> bool:
        """Whether the values are there when the player comes again. Not for bots, on a LAN server
        and for who plays at the machine of the server."""
        ...


class Skins:
    """Models for players and weapons, chosen in a menu that ``command`` opens. The server keeps
    what each player chooses and has bought. ``currency=(data, "points")``: skins are paid with a
    whole number in `PlayerData`; without it with the money of the game."""

    def __init__(
        self,
        command: str = "/skins",
        title: str = "Skins",
        currency: Optional[tuple[PlayerData, str]] = None,
    ) -> None: ...
    def add(
        self,
        name: str,
        model: Optional[str] = None,
        weapon: Optional[str] = None,
        view: Optional[str] = None,
        hand: Optional[str] = None,
        world: Optional[str] = None,
        team: Optional[str] = None,
        access: Optional[str] = None,
        price: int = 0,
        prize: bool = False,
    ) -> None:
        """While the plugin is loaded. ``model``: a folder in models/player. For a ``weapon`` like
        ``"ak47"``: the model as its owner sees it, as the others see it, and on the ground.
        ``team``: ``"t"`` or ``"ct"``. ``access``: letters of admin flags. ``price``: players buy
        it once in the menu and keep it. ``prize``: only ``give`` hands it out."""
        ...
    def show(self, player: Union["Player", int]) -> None:
        """Opens the menu."""
        ...
    def choose(
        self,
        player: Union["Player", int],
        name: Optional[str] = None,
        weapon: Optional[str] = None,
    ) -> None:
        """Without ``name`` the usual look, without ``weapon`` the player model."""
        ...
    def chosen(
        self, player: Union["Player", int], weapon: Optional[str] = None
    ) -> Optional[str]: ...
    def give(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """The skin is theirs from now on. ``False``: it was before."""
        ...
    def take(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """The skin is not theirs any more. ``False``: it was not. Works also for the name of a
        skin that the plugin does not have any more."""
        ...
    def owns(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """Always ``True`` for a skin without a price."""
        ...


class Zone:
    """The places of a plugin with one name: they know who is in them."""

    def __init__(self, name: str) -> None: ...
    def on_enter(self, func: _F) -> _F:
        """Decorator: the function gets the player."""
        ...
    def on_leave(self, func: _F) -> _F:
        """Also when the player dies or leaves the server."""
        ...
    def on_inside(self, every: float = 1.0) -> Callable[[_F], _F]:
        """Again and again for each player inside, the first time when they come."""
        ...
    def add(self, corner: Sequence[float], other: Sequence[float]) -> int:
        """A box until the map ends; gives its number."""
        ...
    def add_round(
        self, center: Sequence[float], radius: float, height: Optional[float] = None
    ) -> int:
        """A round place, ``height`` units down and up from its middle, or without an end."""
        ...
    def resize(
        self,
        place: int,
        radius: float,
        seconds: float = 0.0,
        center: Optional[Sequence[float]] = None,
    ) -> bool:
        """A round place grows, shrinks and wanders in this time. False when it is gone."""
        ...
    def remove(self, place: int) -> bool: ...
    def has(self, player: Union["Player", int]) -> bool: ...
    def players(self) -> list["Player"]: ...
    def places(self) -> list[Any]:
        """Of each place the number and the corners, or the number, the middle and the radius."""
        ...
    def time(self) -> float:
        """In ``on_enter`` and ``on_leave``: when the player crossed the edge, exact to a
        thousandth of a second however fast they are. Elsewhere it is ``mod.time``."""
        ...
    def show(
        self,
        player: Union["Player", int],
        seconds: float = 1.0,
        color: Sequence[int] = (0, 255, 0),
    ) -> None:
        """Draws the edges that are near the player, for nobody else."""
        ...


class Hud:
    """A text on the screen that does not overwrite those of other plugins. ``x`` and ``y`` go
    from 0 to 1, -1 is the middle. ``effect``: ``"flicker"`` or ``"type"``."""

    def __init__(
        self,
        name: str,
        x: float = -1.0,
        y: float = -1.0,
        color: Sequence[int] = (255, 255, 255),
        priority: int = 0,
        effect: Optional[str] = None,
        fade_in: float = 0.0,
        fade_out: float = 0.0,
    ) -> None: ...
    def show(
        self,
        player: Union["Player", int, None],
        text: str,
        seconds: Optional[float] = None,
    ) -> bool:
        """To a player, or to all. Without a time it stays. False while it waits for a place."""
        ...
    def clear(self, player: Union["Player", int, None] = None) -> None: ...


class Entity:
    """One entity. When it is gone, ``valid`` is false and writes are a ``ValueError``, also when
    its place in the server's table has a new entity.

    Every field of the original's ``entvars_t`` is an attribute: ``health``, ``solid``,
    ``movetype``, ``nextthink``, ``owner``, ``sequence``, ``iuser1`` to ``iuser4`` and so on. Here
    are the usual ones. An unknown name is an ``AttributeError``."""

    index: int
    valid: bool
    classname: str
    targetname: str
    netname: str
    health: float
    flags: int
    origin: Vec3
    velocity: Vec3
    angles: Vec3
    """Pitch, yaw, roll."""
    model: str
    """Has to be precached, as ``viewmodel`` and ``weaponmodel``."""
    viewmodel: str
    weaponmodel: str
    skin: int
    body: int
    sequence: int
    frame: float
    framerate: float
    solid: int
    """0 not, 1 trigger, 2 box, 3 box for monsters, 4 brush."""
    movetype: int
    nextthink: float
    """A time of ``mod.time``; then the hook ``think`` comes."""
    owner: Optional["Entity"]
    deadflag: int
    mins: Vec3
    maxs: Vec3
    absmin: Vec3
    absmax: Vec3
    bounds: Optional[tuple[Vec3, Vec3]]
    """The absolute box ``(mins, maxs)``."""
    iuser1: int
    fuser1: float
    vuser1: Vec3
    euser1: Optional["Entity"]

    def __getattr__(self, name: str) -> Any: ...
    def __setattr__(self, name: str, value: Any) -> None: ...

    def set_size(self, mins: Vec3, maxs: Vec3) -> None: ...
    def key_value(self, key: str, value: str) -> None:
        """A key and value as in a map, before ``spawn``."""
        ...
    def spawn(self) -> bool:
        """Lets the game start the entity; false if it did not want to live."""
        ...
    def remove(self) -> None: ...
    def tie(self) -> None:
        """The entity goes when the plugin goes: when it is unloaded, loaded anew or stopped by an
        error."""
    def goes_back(self) -> None:
        """The entity goes back in time with the game (``Rewind``). What a plugin made stays as it
        is without this."""
        ...
    def maker(self) -> Optional[str]:
        """The plugin that made it; `None` for what is of the map or of the game."""
        ...

    def damage(
        self,
        amount: "builtins.float",
        attacker: Optional[Union["Entity", "Player", int]] = None,
        inflictor: Optional[Union["Entity", "Player", int]] = None,
        bits: int = 0,
    ) -> bool:
        """Hurts a hostage, a breakable, a player; whether it was hurt. The arguments are those of
        ``mod.radius_damage``."""
        ...
    def use(
        self,
        by: Optional[Union["Entity", "Player", int]] = None,
        how: int = 3,
        value: "builtins.float" = 0.0,
    ) -> None:
        """What a player at a button does; ``by`` is that player. ``how``: 0 off, 1 on, 2 set,
        3 toggle."""
        ...
    def touch(self, other: Union["Entity", "Player", int]) -> None:
        """The game does what it does when ``other`` runs into the entity."""
        ...
    def think(self) -> None:
        """The game does what the entity does at its ``nextthink``."""
        ...
    def drop_to_floor(self) -> bool:
        """Whether there was a floor within 256 units below."""
        ...
    def walk(self, yaw: "builtins.float", distance: "builtins.float") -> bool:
        """A step on the ground, stairs too; whether there was room."""
        ...
    def play(self, sequence: Union[str, int], speed: "builtins.float" = 1.0) -> None:
        """Plays a sequence of the model, by name or number, from its first frame."""
        ...
    def find_sequence(
        self, name: str
    ) -> Optional[tuple[int, "builtins.float", int, "builtins.float"]]:
        """Its number, how much of the 256 steps of ``frame`` pass in a second, 1 if it loops, and
        how fast it is made to walk. ``None`` if the model has none of that name."""
        ...
    def set_controller(
        self, controller: int, value: "builtins.float"
    ) -> Optional["builtins.float"]:
        """Turns a part of the model, controller 0 to 3, and says where it is now."""
        ...
    def model_box(self, sequence: Optional[int] = None) -> Optional[tuple[Vec3, Vec3]]:
        """The box ``(mins, maxs)`` around one sequence, or the one of the whole model."""
        ...

    def can_see(self, other: Union["Entity", "Player", int]) -> bool:
        """No wall is between its eyes and the eyes or the middle of the other. Where it looks
        does not matter."""
        ...
    def in_view_cone(self, point: Vec3, height: bool = False) -> bool:
        """The point is within what it sees at once, walls or not. Without ``height`` the point
        may be far above or below."""
        ...

    def explode_time(self) -> "builtins.float":
        """When a planted bomb goes off, in server time. Only of the bomb."""
        ...
    def set_explode_time(self, time: "builtins.float") -> None: ...
    def defuser(self) -> Optional["Player"]: ...
    def set_defusing(self, on: bool) -> None:
        """``False`` throws away the time the defuser has spent."""
        ...
    # Of a "hostage_entity".
    def hostage(self) -> HostageInfo: ...
    def set_hostage_leader(self, leader: Optional[Union["Player", "Entity"]]) -> None:
        """The hostage follows somebody, or nobody."""
        ...
    def set_hostage_last_use(self, time: "builtins.float") -> None: ...
    def set_hostage_next_use(self, time: "builtins.float") -> None: ...
    # Of an "armoury_entity".
    def armoury(self) -> ArmouryInfo: ...
    def set_armoury(self, item: "builtins.int", count: Optional["builtins.int"] = None) -> None:
        """Without a ``count`` the number stays as it is."""
        ...
    # Of a "weaponbox".
    def box_weapon(self) -> Optional[BoxWeapon]:
        """None when only ammo is in the box."""
        ...


class Player(
    _PlayerBots,
    _PlayerClients,
    _PlayerCvars,
    _PlayerEntities,
    _PlayerFiles,
    _PlayerMessages,
    _PlayerRound,
    _PlayerWeapons,
):
    """Handle to a CS 1.6 player slot (`0..31`) exposing state reads, mutations, i18n, and UI."""

    slot: int
    index: int
    ent_index: int
    active: bool
    name: str
    steamid: str
    ip: str
    ping: int
    loss: int
    health: float
    max_health: float
    armor: int
    armor_kind: int
    money: int
    frags: int
    deaths: int
    score: Tuple[int, int]
    team: int
    alive: bool
    is_alive: bool
    is_bot: bool
    active_weapon: int
    clip: int
    bpammo: int
    has_defuser: bool
    has_nvg: bool
    admin_flags: int
    lang: str
    origin: Vec3
    velocity: Vec3
    aim_origin: Vec3
    flags: int
    on_ground: bool
    # The buttons (`Button`) of the command that ran last; in the hooks about a command, of that one.
    # In the think `old_buttons` has those of the command before: what is new was just pressed.
    buttons: int
    old_buttons: int
    gravity: float
    maxspeed: float
    godmode: bool
    noclip: bool
    footsteps: bool
    model: Optional[str]
    submodel: "builtins.int"
    rendering: Tuple["builtins.int", Rgb, "builtins.int", "builtins.int"]
    userid: "builtins.int"
    authorized: bool
    connecting: bool
    time_connected: "builtins.float"
    time_in_game: "builtins.float"
    is_hltv: bool
    in_buyzone: bool
    zones: "builtins.int"
    can_plant: bool
    fov: "builtins.int"
    zoom: "builtins.int"
    """``CS_*_ZOOM``: 0 none, 2 first, 3 second, 4 of the AUG and SG552; can be set."""
    has_primary: bool
    has_shield: bool
    has_bomb: bool
    vip: bool
    team_killer: bool
    hostage_kills: "builtins.int"
    last_activity: "builtins.float"
    last_attacker: Tuple[Optional["Player"], "builtins.int", "builtins.int"]

    def __init__(self, slot: int) -> None: ...

    def aiming_at(
        self, distance: "builtins.float" = 9999.0
    ) -> Tuple[Optional["Entity"], "builtins.int", "builtins.float"]: ...
    def take_buttons(self, buttons: "builtins.int") -> None:
        """Takes these buttons from the player before the game sees them; 0 gives them back.

        Take `Button.ATTACK`, `ATTACK2`, `USE` and `RELOAD`. The player's own client does not know:
        one whose jump, duck or walking keys are taken is pulled back all the time.
        """

    def taken_buttons(self) -> Tuple["builtins.int", "builtins.int"]:
        """Of the taken buttons those that are down, and those pressed since the last question."""

    def sees(self, entity: Union["Entity", "Player"]) -> bool: ...
    def set_sees(self, entity: Union["Entity", "Player"], sees: bool = True) -> bool:
        """Hides an entity from this player alone, with its sounds and shots, or shows it again."""

    def observe(self, origin: Vec3, angles: Optional[Vec3] = None, keys: bool = False) -> bool:
        """The player, alive or dead, leaves the body and flies about freely from there until the
        next spawn. With ``keys`` jump and attack change the view as they do for the dead."""

    def hears(self, other: "Player") -> bool: ...
    def set_hears(self, other: "Player", listen: bool = True) -> bool: ...
    def info(self, key: str) -> str: ...
    def set_info(self, key: str, value: str) -> None: ...
    def set_zoom(self, kind: "builtins.int", keep: bool = False) -> None:
        """``keep`` holds the zoom over shots and reloads."""
        ...
    def set_flags(self, flags: Union[str, "builtins.int"]) -> None: ...
    def add_flags(self, flags: Union[str, "builtins.int"]) -> None: ...
    def remove_flags(self, flags: Union[str, "builtins.int"]) -> None: ...
    def set_team_killer(self, on: bool = True, subtract: "builtins.int" = 1) -> None: ...

    def tr(self, key: str, *args: Any, **kwargs: Any) -> str:
        """Translates `key` in this player's active language (`LangCatalog`)."""
        ...

    def has_flag(self, flag: str) -> bool:
        """Returns `True` if this player holds all specified AMXX RBAC flags (e.g. `'t'` for VIP)."""
        ...

    def set_lang(self, code: str) -> bool: ...
    def has_weapon(self, weapon_id: int) -> bool: ...
    def weapon_clip(self, weapon_id: int = 0) -> int: ...
    def bpammo_of(self, weapon_id: int = 0) -> int: ...

    def set_health(self, hp: float) -> None: ...
    def set_max_health(self, hp: float) -> None: ...
    def set_armor(self, amount: int, kind: int = Armor.VESTHELM) -> None: ...
    def set_money(self, amount: int, flash: bool = True) -> None: ...
    def add_money(self, delta: int, flash: bool = True) -> None: ...
    def set_score(self, frags: int, deaths: int) -> None: ...
    def reset_score(self) -> None: ...
    def set_team(self, team: int, model_class: Optional[int] = None) -> None: ...

    def give_item(self, item_name: str) -> None: ...
    def give_custom_weapon(self, id_name: str) -> None: ...
    def strip_weapons(self, keep_knife: bool = False) -> None: ...
    def set_weapon_clip(self, weapon_id: int, clip: int) -> None: ...
    def set_bpammo(self, weapon_id: int, amount: int) -> None: ...
    def set_defuser(self, has: bool = True) -> None: ...
    def set_nvg(self, has: bool = True) -> None: ...
    def drop_slot(self, inv_slot: int) -> None: ...

    def slap(self, damage: int = 0, random_dir: bool = True) -> None: ...
    def slay(self, preserve_frags: bool = False) -> None: ...
    def respawn(self) -> None:
        """Does nothing for spectators and for who still chooses a team or a look. Who comes back so
        may change the team again."""
        ...
    def damage(
        self, amount: float, attacker: Optional[Union["Player", int]] = None, bits: int = 0
    ) -> None: ...

    def set_godmode(self, enabled: bool = True) -> None: ...
    def set_noclip(self, enabled: bool = True) -> None: ...
    def set_maxspeed(self, speed: float) -> None: ...
    def set_gravity(self, gravity: float) -> None: ...
    def set_footsteps(self, silent: bool = True) -> None: ...
    def set_rendering(
        self,
        fx: int = RenderFx.NONE,
        rgb: Rgb = (255, 255, 255),
        mode: int = RenderMode.NORMAL,
        amount: int = 255,
    ) -> None: ...
    # Where the player looks: pitch (down is more), yaw and roll; and the way there, of length one.
    # `set_angles` turns the player.
    view_angles: Vec3
    look_dir: Vec3
    # The entity the player looks through: its own, one with a model, or None for its own again.
    view_entity: "Entity"
    def camera(self, where: Optional[str]) -> bool:
        """The player sees itself from "behind", "left" (over the shoulder) or "above"; None ends
        it."""
    # The menu the player looks at, or None (permission ``menus``). One that is shown for some
    # seconds counts until a key is pressed.
    open_menu: Optional[OpenMenu]
    def close_menu(self) -> bool:
        """Its plugin hears it as if the player had left the menu. False if none is open, and for
        the panels of the game: "team", "class" and "buy_window"."""
    def can_hit(self, target: "Player") -> List[int]:
        """The parts of ``target`` that shots of the player hit, see ``mod.let_hit``."""
    # The voice of the player: 0 by the rules, or a sum of 1 nobody hears it, 2 everybody hears it,
    # 4 it hears everybody.
    voice: int
    def let_hear(self, other: "Player", yes: Optional[bool]) -> None:
        """Decides for these two, before ``voice``; None leaves it to that."""
    def set_model(self, model: str) -> None: ...
    def reset_model(self) -> None: ...
    def set_origin(self, origin: Vec3) -> None: ...
    def set_velocity(self, velocity: Vec3) -> None: ...
    def leap(self, speed: float = 600.0, up: float = 300.0) -> bool:
        """Jumps where the player looks. False in the air."""
        ...
    def set_angles(self, angles: Vec3) -> None: ...

    def stats(self, weapon: Optional[int] = None, round: bool = False) -> Stats:
        """With one weapon or all, on the map or, with ``round``, since the last spawn."""
        ...
    def stats_against(self, other: Optional["Player"] = None) -> Stats:
        """What this player did to the other, or to all, since its last spawn."""
        ...
    def stats_from(self, other: Optional["Player"] = None) -> Stats:
        """What the other, or all, did to this player since its last spawn."""
        ...
    def reset_stats(self) -> None:
        """All numbers start at 0 again, for every plugin but those of AMXX (permission ``entities``)."""
        ...

    def can_see(self, other: Union["Entity", "Player", int]) -> bool:
        """No wall is between its eyes and the eyes or the middle of the other. Where it looks
        does not matter."""
        ...
    def in_view_cone(self, point: Vec3, height: bool = False) -> bool:
        """The point is within what it sees at once, walls or not. Without ``height`` the point
        may be far above or below."""
        ...

    def chat(self, text: str) -> None: ...
    def print(self, text: str) -> None: ...
    def center_print(self, text: str) -> None: ...
    def hud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.35,
        *,
        channel: int = 1,
        rgba: Rgba = (255, 255, 255, 255),
        rgba2: Optional[Rgba] = None,
        effect: int = 0,
        fadein: float = 0.1,
        hold: float = 2.0,
        fadeout: float = 0.2,
        fxtime: float = 0.0,
    ) -> None: ...
    def dhud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.25,
        *,
        rgb: Rgb = (255, 255, 255),
        effect: int = 0,
        fadein: float = 0.1,
        hold: float = 2.0,
        fadeout: float = 0.2,
        fxtime: float = 0.0,
    ) -> None: ...
    def show_motd(self, title: str, body: str) -> None: ...
    def screen_fade(
        self,
        duration: float = 0.5,
        hold: float = 0.1,
        flags: int = 0,
        rgba: Rgba = (0, 0, 0, 128),
    ) -> None: ...
    def screen_shake(
        self, amplitude: float = 4.0, duration: float = 1.0, frequency: float = 2.0
    ) -> None: ...
    def plain_hud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.02,
        *,
        rgb: Rgb = (255, 176, 0),
        channel: int = 4,
    ) -> None: ...
    def bar_time(self, seconds: int) -> None: ...
    def show_menu(self, menu: Menu, page: int = 0, time: int = -1) -> int: ...
    def emit_sound(
        self,
        sample: str,
        channel: int = 0,
        volume: float = 1.0,
        attenuation: float = 0.8,
        pitch: int = 100,
    ) -> None:
        """``attenuation``: 0 is heard everywhere, 4 only close by. ``pitch``: 1 to 255."""
    def kick(self, reason: str = "") -> None: ...


class Fields:
    """What a hook is about, field by field: in ``run_usercmd`` the command of the player (to change
    in phase 0), in ``update_client_data`` what a client is told of its own player, in
    ``add_to_full_pack`` what it is told of an entity (both to change in phase 1). The guide has the
    names. A model can be given by its name; what the original client could not draw is refused."""

    def __getattr__(self, name: str) -> Any: ...
    def __setattr__(self, name: str, value: Any) -> None: ...

class Event:
    """Mutable hook event context delivered to `@mod.hook(...)` callbacks."""

    hook: int
    phase: int

    # Common fields populated according to hook type
    slot: int
    player: Player
    victim: Player
    attacker: Optional[Player]
    killer: Optional[Player]
    player_a: Player
    player_b: Player
    slot_a: int
    slot_b: int
    damage: float
    hitgroup: int
    weapon_id: int
    weapon_name: str
    damage_bits: int
    team_attack: bool
    headshot: bool
    team_kill: bool
    buttons: int
    oldbuttons: int
    should_collide: bool
    item_id: int
    price: int
    team_only: bool
    message: str
    menu_id: int
    item_index: int
    info: str
    round_num: int  # the round that starts, 1 for the first of a match
    winner: int
    reason: int
    bonus: int
    origin: Vec3
    has_kit: bool
    ent_index: int
    command: str
    arg1: str
    args: str
    frametime: float
    # `run_usercmd`, `update_client_data`, `add_to_full_pack`
    fields: "Fields"
    # `entity_sound`, `eng_emit_sound`
    sample: str
    channel: int
    volume: float
    attenuation: float
    pitch: int
    # `rewound`, `player_blind`
    seconds: float
    map_name: str
    max_clients: int
    classname: str
    ent_a: int
    ent_b: int
    send_weapons: bool
    viewmodel: int
    fov: float
    has_data: bool
    viewer: int
    hostflags: int
    in_pvs: bool
    is_self: bool
    included: bool
    msec: int
    victim_slot: int
    attacker_slot: int
    direction: Vec3
    anim: int
    predicted: bool
    # `player_blind`
    alpha: int
    hold: float
    old_team: int
    team: int
    spot: Union["Entity", int, None]
    entity: "Entity"
    other: "Entity"
    inflictor: Optional["Entity"]
    shooter: "Entity"
    takes_damage: bool
    start: Vec3
    end: Vec3
    normal: Vec3
    authid: str
    request: int
    cvar: str
    value: str
    old: str
    new: str
    # `user_message`: `place` is where it is seen or heard, `values` what it says
    name: str
    place: Optional[Vec3]
    values: list[Union[int, float, str]]
    # `map_key_values`
    keys: dict[str, str]
    # `entity_use`: 0 off, 1 on, 2 set, 3 toggle
    activator: Optional["Entity"]
    caller: Optional["Entity"]
    use_type: int
    # `set_model`
    model: str
    # `log_event`: the line, and its parts split at quotes and brackets
    line: str
    parts: list[str]


class Vfx:
    """1-line Protocol 48 `TE_*` VFX builder (accessible as `vfx` or `mod.vfx`)."""

    def shockwave_ring(
        self,
        origin: Vec3,
        radius: float = 200.0,
        rgba: Rgba = (0, 200, 255, 255),
        life: int = 10,
        width: int = 16,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def laser_beam(
        self,
        start: Vec3,
        end: Vec3,
        rgba: Rgba = (255, 0, 0, 255),
        life: int = 10,
        width: int = 10,
        noise: int = 0,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def follow_trail(
        self,
        ent_index: Union[Player, Entity, int],
        rgba: Rgba = (0, 255, 0, 255),
        life: int = 15,
        width: int = 6,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def kill_beam(
        self,
        ent_index: Union[Player, Entity, int],
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def aura_light(
        self,
        origin: Vec3,
        radius: int = 20,
        rgb: Rgb = (255, 215, 0),
        life: int = 10,
        decay: int = 15,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def sparks(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None: ...

    def implosion(
        self,
        origin: Vec3,
        radius: int = 100,
        count: int = 20,
        life: int = 10,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def teleport_splash(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None: ...

    def lava_splash(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None: ...

    def explosion(
        self,
        origin: Vec3,
        scale: int = 30,
        flags: int = 0,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def blood_stream(
        self,
        origin: Vec3,
        direction: Vec3,
        color: int = 70,
        speed: int = 120,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def world_decal(
        self,
        origin: Vec3,
        decal_name: str,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...


class Storage:
    """Per-plugin persistent key-value storage preserved across live hot-reloads."""

    def get(self, key: str, default: Any = None) -> Any: ...
    def set(self, key: str, value: Any) -> None: ...
    def delete(self, key: str) -> bool: ...
    def keys(self) -> list[str]: ...
    def items(self) -> list[Tuple[str, str]]: ...
    def __getitem__(self, key: str) -> str: ...
    def __setitem__(self, key: str, value: Any) -> None: ...
    def __delitem__(self, key: str) -> None: ...
    def __contains__(self, key: str) -> bool: ...
    def __len__(self) -> int: ...


class Leaderboard:
    """Shared O(log N) sorted leaderboard store (`/rank`, `/top15`, `csx`)."""

    def upsert(
        self, table: str, key: str, score: float, payload: Any = ""
    ) -> None: ...
    def rank(self, table: str, key: str) -> Optional[dict[str, Any]]: ...
    def top(
        self, table: str, offset: int = 0, limit: int = 15
    ) -> list[dict[str, Any]]: ...
    def count(self, table: str) -> int: ...
    def remove(self, table: str, key: str) -> bool: ...


class Mod(
    _ModClients,
    _ModCvars,
    _ModEntities,
    _ModClock,
    _ModFiles,
    _ModMap,
    _ModMessages,
    _ModLooking,
    _ModPlaces,
    _ModRound,
    _ModWeapons,
):
    """Singleton plugin host interface (`from cs16 import mod`)."""

    vfx: Vfx
    storage: Storage
    leaderboard: Leaderboard
    id: str
    time: float
    frametime: float
    max_clients: int
    map_name: str

    def info(
        self,
        *,
        id: Optional[str] = None,
        name: Optional[str] = None,
        version: Optional[str] = None,
        author: Optional[str] = None,
        description: Optional[str] = None,
        permissions: Optional[Sequence[str]] = None,
        fuel_per_frame: Optional[int] = None,
    ) -> Callable[[_F], _F]: ...

    def hook(
        self,
        hook: Union[str, int],
        phase: Optional[Union[str, int]] = None,
        priority: int = 0,
        *,
        post: Optional[bool] = None,
        only: Union[str, Sequence[str], None] = None,
    ) -> Callable[[_F], _F]:
        """``only``: the names the hook is for. For ``user_message`` those of messages, for
        ``think``, ``touch``, ``entity_use``, ``entity_sound``, ``set_model``, ``spawn_entity``
        and ``map_key_values`` classes of entities, for ``log_event`` a part of the line."""
        ...

    def chat_command(
        self,
        *commands: Union[str, Sequence[str]],
        suppress: bool = True,
        flags: "builtins.int" = 0,
        description: str = "",
    ) -> Callable[[_F], _F]:
        """The function gets `(player, args: str, line: str)`: what follows the command as one
        string, and the whole line. For a list of words take `args.split()`. It may take fewer.
        With ``flags`` (``ADMIN_*`` numbers) a player needs one of them."""
        ...

    def console_command(
        self,
        *commands: Union[str, Sequence[str]],
        flags: "builtins.int" = 0,
        description: str = "",
    ) -> Callable[[_F], _F]:
        """A command of the server's console and of the players' consoles. The function gets the
        player, ``None`` for the server, and the list of words after the command. A text it
        returns is printed for who typed the command."""
        ...

    def timer(
        self, interval: float, repeat: bool = True, arg: int = 0
    ) -> Callable[[_F], _F]: ...

    def export_fn(
        self, name: str, callback: Optional[Callable[..., Any]] = None
    ) -> Callable[[_F], _F]: ...

    def on_event(
        self, event_name: str, callback: Optional[Callable[..., Any]] = None
    ) -> Callable[[_F], _F]: ...

    def players(
        self, *, alive_only: bool = False, team: Optional[int] = None
    ) -> list[Player]: ...
    def all_players(self) -> list[Player]: ...
    def player(self, slot: int) -> Optional[Player]: ...
    def entity(self, index: int) -> Optional[Entity]: ...
    def entities(self, classname: Optional[str] = None) -> list[Entity]: ...
    def remove_entity(self, index: int) -> None: ...

    def menu(
        self,
        title: str,
        callback: Optional[Callable[..., Any]] = None,
        *,
        per_page: int = 7,
        allow_exit: bool = True,
        back_label: Optional[str] = None,
        next_label: Optional[str] = None,
        exit_label: Optional[str] = None,
        number_color: str = "\\r",
    ) -> Menu: ...

    def chat_all(self, text: str) -> None: ...
    def print_all(self, text: str) -> None: ...
    def center_print(
        self, text: str, slot: Optional[Union[Player, int]] = None
    ) -> None: ...
    def hud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.35,
        *,
        slot: Optional[Union[Player, int]] = None,
        channel: int = 1,
        rgba: Rgba = (255, 255, 255, 255),
        rgba2: Optional[Rgba] = None,
        effect: int = 0,
        fadein: float = 0.1,
        hold: float = 2.0,
        fadeout: float = 0.2,
        fxtime: float = 0.0,
    ) -> None: ...
    def dhud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.25,
        *,
        slot: Optional[Union[Player, int]] = None,
        rgb: Rgb = (255, 255, 255),
        effect: int = 0,
        fadein: float = 0.1,
        hold: float = 2.0,
        fadeout: float = 0.2,
        fxtime: float = 0.0,
    ) -> None: ...
    def screen_fade(
        self,
        duration: float = 0.5,
        hold: float = 0.1,
        flags: int = 0,
        rgba: Rgba = (0, 0, 0, 128),
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...
    def screen_shake(
        self,
        amplitude: float = 4.0,
        duration: float = 1.0,
        frequency: float = 2.0,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None: ...

    def tr(
        self,
        key: str,
        *args: Any,
        slot: Optional[Union[Player, int]] = None,
        **kwargs: Any,
    ) -> str: ...
    def load_lang_toml(self, src: str) -> int: ...
    def load_lang_amxx(self, src: str) -> int: ...

    def cvar(self, name: str, default: str = "") -> str: ...
    def server_info(self, key: str) -> Optional[str]:
        """A key of ``serverinfo``, which everybody can ask the server for."""
    def set_server_info(self, key: str, value: str) -> None:
        """Changes the cvar of this name, too, if there is one. "" takes the key out."""
    def local_info(self, key: str) -> Optional[str]:
        """A key of ``localinfo``, which only the server and its plugins see."""
    def set_local_info(self, key: str, value: str) -> None: ...
    def is_map_valid(self, name: str) -> bool:
        """Whether the server has this map."""
    def is_dedicated_server(self) -> bool:
        """False in a game that a player hosts in its own client."""
    def game_name(self) -> str:
        """What the list of servers shows as the game."""
    def set_game_name(self, name: Optional[str] = None) -> None:
        """At most 63 bytes, until the plugin is unloaded; without a name it is the game's own
        again. Permission ``cvars``."""
    def on_pause(self, func: _F) -> _F:
        """Called before this plugin is paused (``mod_pause``, web admin). Permission ``timers``."""
    def on_unpause(self, func: _F) -> _F:
        """Called when this plugin goes on after a pause. Permission ``timers``."""
    def cvar_float(self, name: str, default: float = 0.0) -> float: ...
    def cvar_int(self, name: str, default: int = 0) -> int: ...
    def set_cvar(self, name: str, value: Any) -> None: ...

    def set_timer(
        self,
        delay_sec: float,
        callback: Callable[..., Any],
        repeat: bool = False,
        arg: int = 0,
    ) -> int: ...
    def cancel_timer(self, timer_id: int) -> None: ...

    def register_custom_weapon(self, spec: CustomWeapon) -> None: ...
    def call_fn(self, name: str, *args: Any) -> Any: ...
    def emit_event(self, event_name: str, payload: Any = "") -> None: ...
    def http_post_json(
        self,
        url: str,
        body: Union[str, dict[str, Any], list[Any]],
        callback: Optional[Callable[[int, str, Optional[str]], Any]] = None,
    ) -> bool: ...

    def precache_sound(self, sample: str) -> None: ...
    def emit_sound(
        self,
        ent_index: Union[Player, Entity, int],
        sample: str,
        channel: int = 0,
        volume: float = 1.0,
        attenuation: float = 0.8,
        pitch: int = 100,
    ) -> None: ...
    def change_level(self, map_name: str) -> None: ...
    def server_exec(self, line: str) -> None: ...
    def end_round(self, winner: Optional[int] = None, text: Optional[str] = None) -> bool:
        """Ends the round for ``Team.T``, ``Team.CT`` or, without a winner, as a draw. Everybody
        reads the text in the middle. False when the round is over already or a plugin does not
        let it end. While a ``GameMode`` runs use its ``win``: this does nothing then."""
        ...
    def trace_fraction(self, start: Vec3, end: Vec3) -> float: ...
    def stand_spot(self, point: Vec3, max_drop: float = 64.0) -> Optional[Vec3]:
        """Origin of a standing player dropped from ``point`` onto the floor, or ``None`` if
        it does not fit there (in a wall, water, sky or ``trigger_hurt``). Without collision
        data the point itself."""
        ...
    def walk_area(
        self, mins: Vec3, maxs: Vec3, max_distance: float, spacing: float = 0
    ) -> list[dict[str, Any]]:
        """Spots a standing player can walk to from inside the box, nearest first:
        ``{"origin", "distance", "parent"}``. They are 32 units apart, and 6144 at most; with a
        ``spacing`` only those that are so far from each other, over a whole large map."""
        ...
    def log(self, *args: Any) -> None: ...


mod: Mod
vfx: Vfx
