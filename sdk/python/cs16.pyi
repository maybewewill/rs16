"""PEP 484 type stubs for the `rs16` pure-Rust zero-compile Python 3 plugin API.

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
    """Holds the color codes for chat lines and menu texts. Put a code before the text it colors.

    Note: The chat codes work in chat lines, the MENU codes work in menu titles and labels.
    Note: A color holds until the next color code.
    Example:
        mod.chat_all(Color.GREEN + "Server:" + Color.DEFAULT + " welcome")
    """

    DEFAULT: str = "\x01"
    """Holds the code of the normal chat color (\\x01). Put it after a colored part to go back.

    Example:
        player.chat(Color.GREEN + "[Shop] " + Color.DEFAULT + "Sold out")
    AMXX: client_print_color
    """
    NORMAL: str = "\x01"
    """Holds the same code as Color.DEFAULT (\\x01), the normal chat color.

    Example:
        player.chat(Color.GREEN + "Tip: " + Color.NORMAL + "type /shop")
    AMXX: client_print_color
    """
    YELLOW: str = "\x01"
    """Holds the same code as Color.DEFAULT (\\x01). The normal chat color of the game is the yellow
    one.

    Example:
        player.chat(Color.YELLOW + "The same as the normal chat color")
    AMXX: client_print_color
    """
    TEAM: str = "\x03"
    """Holds the code of the team color (\\x03).

    Note: In mod.chat_all and player.chat each reader sees the color of their own team.
    Example:
        player.chat(Color.TEAM + "Your team color")
    AMXX: print_team_default
    """
    GREEN: str = "\x04"
    """Holds the code of the green chat color (\\x04).

    Example:
        mod.chat_all(Color.GREEN + "Server:" + Color.DEFAULT + " welcome")
    AMXX: client_print_color
    """

    MENU_YELLOW: str = "\\y"
    """Holds the menu code for yellow text (\\y).

    Note: The menu title is yellow already.
    Example:
        menu = mod.menu("Shop " + Color.MENU_YELLOW + "(sale)")
        menu.add_item("Knife " + Color.MENU_WHITE + "free")
    AMXX: show_menu
    """
    MENU_WHITE: str = "\\w"
    """Holds the menu code for white text (\\w), the normal color of menu lines.

    Example:
        menu = mod.menu("Shop " + Color.MENU_YELLOW + "(sale)")
        menu.add_item("Knife " + Color.MENU_WHITE + "free")
    AMXX: show_menu
    """
    MENU_RED: str = "\\r"
    """Holds the menu code for red text (\\r).

    Example:
        menu.add_item("AWP " + Color.MENU_RED + "4750$")
    AMXX: show_menu
    """
    MENU_GREY: str = "\\d"
    """Holds the menu code for grey text (\\d), as used for lines that are closed.

    Example:
        menu.add_text(Color.MENU_GREY + "More soon")
    AMXX: show_menu
    """
    MENU_RIGHT: str = "\\R"
    """Holds the menu code that moves the rest of the line to the right edge (\\R).

    Example:
        menu.add_item("Armor" + Color.MENU_RIGHT + "650$")
    AMXX: show_menu
    """


class HookAction:
    """Holds the four values that a hook or command function can return to say what happens next.

    Note: Returning nothing, or anything that is not one of these numbers (True or 7, for example),
        means CONTINUE in a hook.
    Note: When several callbacks or plugins answer, the strongest value counts: SUPERCEDE, then
        OVERRIDE, then HANDLED, then CONTINUE.
    Note: Callbacks of one plugin run from the lowest priority number to the highest. They share one
        event, so a later one sees the changed fields.
    Note: Chat and console commands read the return value differently, see Mod.chat_command and
        Mod.console_command.
    Note: The plugins after this one see the changed fields, too.
    Note: A text returned in a pre hook of client_command or server_command is printed in the
        console of who typed the command. It counts as HANDLED, so the game does not run the
        command.
    Example:
        @mod.hook("player_say")
        def no_bad_words(ev):
            if "idiot" in ev.message:
                ev.player.chat("Please stay polite.")
                return HookAction.SUPERCEDE
    AMXX: PLUGIN_CONTINUE, PLUGIN_HANDLED, HAM_IGNORED, HAM_SUPERCEDE, FMRES_IGNORED, FMRES_SUPERCEDE
    """

    CONTINUE: int = 0
    """Lets things go on as normal (value 0). Returning nothing does the same.

    Note: Pre hook: the other callbacks run, then the game does the action, then the post hooks run.
    Note: Post hook: the other post callbacks run. Nothing else happens.
    Note: A field that a pre hook changed, such as ev.damage or ev.message, stays changed. The game
        and the plugins after this one use the new value.
    Example:
        @mod.hook("player_say", priority=10)
        def watch_chat(ev):
            mod.log(ev.player.name, "says", ev.message)
            return HookAction.CONTINUE
    AMXX: PLUGIN_CONTINUE, HAM_IGNORED, FMRES_IGNORED
    """
    HANDLED: int = 1
    """Marks the event as dealt with (value 1). Later callbacks still run.

    Note: Pre hook, most events (chat, damage and so on): the game still does the action.
    Note: Pre hook client_command: the game does not run the command. The post hook still runs.
    Note: Pre hook server_command: the command is not run and the post hook is not called.
    Note: Post hook: has no effect of its own. A changed field counts where the hook lets you change
        one after the event, such as add_to_full_pack.
    Note: Porting from AMX Mod X: a chat hook that returned PLUGIN_HANDLED to hide the line has to
        return SUPERCEDE here.
    Note: A field changed in a pre hook stays changed, as with CONTINUE.
    Example:
        @mod.hook("client_command")
        def no_suicide(ev):
            if ev.command == "kill":
                return HookAction.HANDLED
    AMXX: PLUGIN_HANDLED, HAM_HANDLED, FMRES_HANDLED
    """
    OVERRIDE: int = 2
    """Says that the changed values of the event are to be used (value 2). The action still happens.

    Note: Pre hook: fields you changed, such as ev.damage, ev.message or ev.price, replace the
        game's values. Without a change it acts like CONTINUE.
    Note: Post hook: has no effect of its own. A changed field counts where the hook lets you change
        one after the event, such as add_to_full_pack.
    Note: You do not have to return it: a changed field counts with CONTINUE, HANDLED and no return,
        too.
    Example:
        @mod.hook("player_take_damage")
        def half_damage_for_bob(ev):
            if ev.victim.name == "Bob":
                ev.damage = ev.damage / 2
                return HookAction.OVERRIDE
    AMXX: HAM_OVERRIDE, FMRES_OVERRIDE
    """
    SUPERCEDE: int = 3
    """Stops the action (value 3).

    Note: Pre hook: the game does not do the action (no damage, the chat line is not shown, the
        command is not run). Later callbacks of this plugin and of other plugins are not called.
    Note: Pre hook: the post hook is usually not called. client_command is an exception, its post
        hook runs anyway.
    Note: What can be stopped depends on the hook, see the text of each hook.
    Note: Post hook: nothing is undone, but the post callbacks that would come after this one are
        skipped, also those of other plugins.
    Note: Many hooks, player_spawn among them, run as post hooks unless you ask for HookPhase.PRE.
        SUPERCEDE in them stops nothing.
    Example:
        @mod.hook("player_say")
        def no_bad_words(ev):
            if "idiot" in ev.message:
                ev.player.chat("Please stay polite.")
                return HookAction.SUPERCEDE
    AMXX: PLUGIN_HANDLED, HAM_SUPERCEDE, FMRES_SUPERCEDE
    """


class HookPhase:
    """Holds the two times a hook can be called at: before the game does something, or after it.

    Note: mod.hook also takes the texts "pre" and "post", or post=True.
    Note: Without a phase, mod.hook picks post for player_spawn, player_killed, player_death,
        round_start, round_end, freeze_time_end, player_post_think, client_put_in_server,
        client_disconnect, bomb_planted, bomb_defused, bomb_exploded, hostage_rescued, grenade_throw
        and every event that is only told afterwards. All other hooks default to pre.
    Example:
        @mod.hook("player_jump", HookPhase.PRE)
        def before_jump(ev):
            ev.player.chat("You jumped")
    AMXX: RegisterHam, register_forward
    """

    PRE: int = 0
    """Holds 0: the hook runs before the game acts, so it can change or stop the action.

    Note: Some events are only told afterwards. mod.hook raises ValueError for a pre hook on them.
    Example:
        @mod.hook("player_jump", HookPhase.PRE)
        def before_jump(ev):
            ev.player.chat("You jumped")
    AMXX: register_forward
    """
    POST: int = 1
    """Holds 1: the hook runs after the game has acted.

    Note: Returning a HookAction here does not undo anything.
    Example:
        @mod.hook("player_say", HookPhase.POST)
        def after_say(ev):
            mod.log("shown in chat:", ev.message)
    AMXX: register_forward
    """


class HookId:
    """Holds the numbers of all hooks for `@mod.hook(...)`; the snake case name of a hook works the
    same.

    Note: The phase is `pre` (before the game acts) or `post` (after). Without `phase` or `post=`
        each hook has its own default, named in its entry.
    Note: A plugin is not entered again while one of its own calls runs. A pre hook that this call
        sets off is skipped for that plugin, a post hook comes later.
    Note: In a pre hook `HookAction.SUPERCEDE` stops what the game was about to do, where the entry
        says so.
    Example:
        @mod.hook(HookId.PLAYER_SPAWN, phase="post")
        def spawned(ev):
            ev.player.set_armor(100)
    """

    SERVER_ACTIVATE: int = 1
    """Runs when a map has been loaded and the server starts it. Both phases, default pre.

    AMXX: plugin_cfg, FM_ServerActivate
    """
    SERVER_DEACTIVATE: int = 2
    """Runs when the map ends, before a map change or shutdown. Both phases, default pre.

    AMXX: plugin_end, FM_ServerDeactivate
    """
    SPAWN_ENTITY: int = 3
    """Runs when the engine asks the game to spawn an entity, for example while a map loads. Both
    phases, default pre.

    Note: `SUPERCEDE` in pre: the game does not spawn it. `only=` takes class names.
    AMXX: FM_Spawn, Ham_Spawn
    """
    CLIENT_CONNECT: int = 4
    """Runs when a client connects. Both phases, default pre.

    Note: `SUPERCEDE` in pre rejects the connection.
    AMXX: client_connect
    """
    CLIENT_PUT_IN_SERVER: int = 5
    """Runs when a player has finished joining and is in the game. Both phases, default post.

    Note: For the bots of the server only the post phase comes.
    Note: Messages you send here reach the player: the server keeps them until the game of the
        player can show them.
    AMXX: client_putinserver
    """
    CLIENT_DISCONNECT: int = 6
    """Runs when a player leaves. Both phases, default post.

    AMXX: client_disconnected
    """
    CLIENT_COMMAND: int = 7
    """Runs for a command that a client sends, such as `say` or `jointeam`. Both phases, default pre.

    Note: `HANDLED` or `SUPERCEDE` in pre keeps the game from handling it.
    Note: Key presses in a plugin menu and the `/lang` chat line do not reach it.
    AMXX: client_command, register_clcmd
    """
    CLIENT_USERINFO_CHANGED: int = 8
    """Runs when a client changes its user info, such as its name or model. Both phases, default pre.

    AMXX: client_infochanged
    """
    RUN_USERCMD: int = 9
    """Runs for every command of a player before the game moves the player. Both phases, default pre.

    Note: `ev.fields` can be changed in pre. `SUPERCEDE` in pre throws the command away.
    AMXX: FM_CmdStart
    """
    POST_USERCMD: int = 10
    """Runs after a command of a player, around the end of the player's frame work. Both phases,
    default pre.

    AMXX: FM_CmdEnd
    """
    START_FRAME: int = 11
    """Runs every server frame. Both phases, default pre.

    Note: `SUPERCEDE` in pre skips the game's own frame.
    AMXX: server_frame, FM_StartFrame
    """
    THINK: int = 12
    """Runs when the time `nextthink` of an entity has come. Both phases, default pre.

    Note: `only=` takes class names.
    AMXX: FM_Think, Ham_Think
    """
    TOUCH: int = 13
    """Runs when one entity touches another. Both phases, default pre.

    Note: `only=` takes class names.
    AMXX: FM_Touch, register_touch, Ham_Touch
    """
    BLOCKED: int = 14
    """Runs when something is in the way of a moving entity such as a door. Both phases, default pre.

    AMXX: FM_Blocked, Ham_Blocked
    """
    UPDATE_CLIENT_DATA: int = 15
    """Runs when the server prepares what a client is told about its own player. Both phases, default
    pre.

    Note: `ev.fields` works in post only.
    Note: In pre `ev.fov` and `ev.viewmodel` are `None` until a hook sets them.
    AMXX: FM_UpdateClientData
    """
    GET_WEAPON_DATA: int = 16
    """Runs when the server prepares the weapon data for a client. Both phases, default pre.

    Note: In pre `ev.has_data` is `None` until a hook sets it.
    """
    SERVER_COMMAND: int = 17
    """Runs for a command of the server console or rcon that reaches the game. Both phases, default
    pre.

    Note: `HANDLED` or `SUPERCEDE` in pre stops it. A text that the function returns is printed to
        the console and stops the command, too.
    AMXX: register_srvcmd
    """
    ADD_TO_FULL_PACK: int = 18
    """Runs when the server decides what one client is told about one entity. Both phases, default pre.

    Note: Runs very often; use `only=` with class names. `ev.fields` works in post only.
    Note: `ev.player` and `ev.entity` belong to the viewer; the entity that is sent is
        `ev.ent_index`.
    Note: In pre `ev.included` is `None` until a hook sets it.
    AMXX: FM_AddToFullPack
    """
    MAP_KEY_VALUES: int = 19
    """Runs for each entity of the map with its keys, before it spawns. Pre only.

    Note: Change keys with `mod.set_map_key`. `only=` takes class names.
    AMXX: FM_KeyValue, Ham_Keyvalue
    """
    CLIENT_AUTHORIZED: int = 20
    """Runs once per player and map when the Steam id is told. Post only.

    AMXX: client_authorized
    """
    CLIENT_CVAR_VALUE: int = 21
    """Runs when a client answers a question about one of its cvars. Post only."""
    CVAR_CHANGED: int = 22
    """Runs when a public cvar of the server differs from the last frame. Post only."""
    LOG_EVENT: int = 23
    """Runs for each line the game writes to the server log. Post only.

    AMXX: register_logevent
    """
    USER_MESSAGE: int = 24
    """Runs for a message the game sends to clients. Both phases, default pre.

    Note: `only=` takes message names. Change values in pre with `mod.set_message_value`.
        `SUPERCEDE` in pre stops the message and the post phase.
    AMXX: register_message, register_event
    """
    ENTITY_USE: int = 25
    """Runs when a player or an entity uses an entity. Both phases, default pre.

    Note: `SUPERCEDE` in pre: the use does not happen. `only=` takes class names.
    AMXX: Ham_Use
    """
    SET_MODEL: int = 26
    """Runs when the game gives an entity its model. Both phases, default pre.

    Note: `only=` takes class names.
    AMXX: FM_SetModel
    """
    PLAYER_DEATH: int = 30
    """Runs after a player has died, with the same fields as `PLAYER_KILLED`. Post only.

    Note: `phase="pre"` raises `ValueError`. To stop a death use `PLAYER_KILLED`.
    AMXX: register_event("DeathMsg"), client_death
    """
    ROUND_START: int = 31
    """Runs when a new round starts. Both phases, default post.

    AMXX: register_event("HLTV")
    """
    PLAYER_SPAWN: int = 32
    """Runs when a player spawns. Both phases, default post.

    Note: `SUPERCEDE` in pre stops the spawn.
    AMXX: Ham_Spawn
    """
    PLAYER_TAKE_DAMAGE: int = 33
    """Runs when a player is about to take damage and after it was taken. Both phases, default pre.

    Note: Pre can change `damage` or stop the damage with `SUPERCEDE`. Post comes only if damage was
        taken.
    Note: The hit group has already counted here. Change it in `PLAYER_TRACE_ATTACK`.
    AMXX: Ham_TakeDamage, client_damage
    """
    PLAYER_KILLED: int = 34
    """Runs when a player is killed. Both phases, default post.

    Note: `SUPERCEDE` in pre keeps the player alive with at least 1 health.
    AMXX: Ham_Killed, client_death
    """
    PLAYER_PRE_THINK: int = 35
    """Runs for a player at the start of each command, before movement. Both phases, default pre.

    AMXX: client_PreThink, Ham_Player_PreThink
    """
    PLAYER_POST_THINK: int = 36
    """Runs for a player after movement in each command. Both phases, default post.

    AMXX: client_PostThink, Ham_Player_PostThink
    """
    PLAYER_JUMP: int = 37
    """Runs when a player jumps. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops the game's jump handling.
    AMXX: Ham_Player_Jump
    """
    PLAYERS_SHOULD_COLLIDE: int = 38
    """Runs when movement asks whether two players block each other. Pre only.

    Note: Set `ev.should_collide`. `phase="post"` raises `ValueError`.
    AMXX: FM_ShouldCollide
    """
    CAN_BUY_ITEM: int = 39
    """Runs when a player is about to buy an item and again after the purchase. Both phases, default
    pre.

    Note: Pre can change `price` or refuse with `SUPERCEDE`.
    AMXX: CS_OnBuy
    """
    CAN_HAVE_PLAYER_ITEM: int = 40
    """Runs when a player is about to get a weapon. Both phases, default pre.

    Note: `SUPERCEDE` in pre refuses the weapon.
    AMXX: Ham_AddPlayerItem
    """
    WEAPON_DEPLOY: int = 41
    """Runs when a player draws a weapon. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops the game's deploy.
    AMXX: Ham_Item_Deploy
    """
    WEAPON_PRIMARY_ATTACK: int = 42
    """Runs when a weapon makes its primary attack. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops the attack.
    AMXX: Ham_Weapon_PrimaryAttack
    """
    WEAPON_RELOAD: int = 43
    """Runs when a weapon is told to reload. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops it.
    AMXX: Ham_Weapon_Reload
    """
    PLAYER_SAY: int = 44
    """Runs when a player writes in the chat. Both phases, default pre.

    Note: Pre can change `message` or hide the line with `SUPERCEDE`.
    AMXX: register_clcmd("say")
    """
    MENU_SELECT: int = 45
    """Runs when a player presses a key in a menu. Both phases, default pre.

    Note: For the menus of the game only the pre phase comes, with `menu_id` 0. Leaving a plugin
        menu does not run it.
    AMXX: menuselect
    """
    FREEZE_TIME_END: int = 46
    """Runs when the freeze time of a round ends. Both phases, default post.

    AMXX: register_logevent("Round_Start")
    """
    ROUND_END: int = 47
    """Runs when a round ends. Both phases, default post.

    Note: `SUPERCEDE` in pre keeps the round going.
    AMXX: register_event("SendAudio")
    """
    BOMB_PLANTING: int = 48
    """Runs when a player starts to plant the bomb. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops the planting.
    AMXX: bomb_planting
    """
    BOMB_PLANTED: int = 49
    """Runs when the bomb has been planted. Both phases, default post.

    Note: `SUPERCEDE` in pre cancels the plant.
    AMXX: bomb_planted
    """
    BOMB_DEFUSING: int = 50
    """Runs when a player starts to defuse the bomb. Both phases, default pre.

    AMXX: bomb_defusing
    """
    BOMB_DEFUSED: int = 51
    """Runs when the bomb has been defused. Both phases, default post.

    AMXX: bomb_defused
    """
    BOMB_EXPLODED: int = 52
    """Runs when the bomb explodes. Both phases, default post.

    AMXX: bomb_explode
    """
    HOSTAGE_TOUCHED: int = 53
    """Runs when a player uses a hostage. Both phases, default pre.

    AMXX: register_logevent("Touched_A_Hostage")
    """
    HOSTAGE_RESCUED: int = 54
    """Runs when a hostage is rescued. Both phases, default post.

    AMXX: register_logevent("Rescued_A_Hostage")
    """
    GRENADE_THROW: int = 55
    """Runs when a player throws a grenade. Both phases, default post.

    Note: In pre the grenade does not exist yet: `ent_index` is `None`.
    AMXX: grenade_throw
    """
    PLAYER_TRACE_ATTACK: int = 56
    """Runs when a bullet or blade hits a player, before armor and hit group change the damage. Both
    phases, default pre.

    Note: Pre can change `damage` and `hitgroup` or drop the hit with `SUPERCEDE`.
    AMXX: Ham_TraceAttack
    """
    PLAYER_DUCK: int = 57
    """Runs with every command of a living player, where the game handles ducking. Both phases, default
    pre.

    Note: `SUPERCEDE` in pre stops the game's duck handling.
    AMXX: Ham_Player_Duck
    """
    PLAYER_RESET_MAX_SPEED: int = 58
    """Runs when the game works out the top speed of a player again. Both phases, default pre.

    Note: `SUPERCEDE` in pre keeps the speed as it is.
    AMXX: Ham_CS_Player_ResetMaxSpeed
    """
    PLAYER_RESPAWN: int = 59
    """Runs when a player is about to spawn for a new round. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops that.
    AMXX: Ham_CS_RoundRespawn
    """
    WEAPON_SECONDARY_ATTACK: int = 60
    """Runs when a weapon makes its secondary attack. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops it.
    AMXX: Ham_Weapon_SecondaryAttack
    """
    WEAPON_IDLE: int = 61
    """Runs when the game lets a weapon idle. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops it.
    AMXX: Ham_Weapon_WeaponIdle
    """
    WEAPON_HOLSTER: int = 62
    """Runs when a player puts a weapon away. Both phases, default pre.

    Note: `SUPERCEDE` in pre stops the game's holster code.
    AMXX: Ham_Item_Holster
    """
    WEAPON_ANIMATION: int = 63
    """Runs when a weapon plays an animation in the hands of its owner. Both phases, default pre.

    Note: `SUPERCEDE` in pre keeps the animation from being sent.
    AMXX: Ham_Weapon_SendWeaponAnim
    """
    BUY_ATTEMPT: int = 64
    """Runs when a living player asks for an item, before anything is checked. Pre only.

    Note: `SUPERCEDE` refuses.
    AMXX: CS_OnBuyAttempt
    """
    ROUND_END_CHECK: int = 65
    """Runs when the game looks whether a round is won. Pre only.

    Note: `SUPERCEDE` holds the round open for this check.
    """
    TEAM_CHANGE: int = 66
    """Runs when a player is in another team. Post only."""
    SPAWN_POINT: int = 67
    """Runs when the game chooses where a player spawns. Pre only.

    Note: Set `ev.spot` to an entity and return nothing or `OVERRIDE`.
    """
    WEAPON_BOX_DROPPED: int = 68
    """Runs when a dropped weapon lies on the ground in its box. Post only.

    AMXX: Ham_Item_Drop
    """
    ENTITY_TAKE_DAMAGE: int = 69
    """Runs when an entity that is not a player is hit by damage. Both phases, default pre.

    Note: Also for entities the game does not hurt (`takes_damage` False), in pre only. Pre can
        change `damage` or stop it with `SUPERCEDE`.
    AMXX: Ham_TakeDamage
    """
    BULLET: int = 70
    """Runs when a bullet hits something, a wall too. Pre only.

    Note: `SUPERCEDE` ends the bullet there. `mod.redirect_bullet` sends it elsewhere.
    AMXX: FM_TraceLine
    """
    REWOUND: int = 71
    """Runs after the game was set back in time with `Rewind`. Post only."""
    PLAYER_BLIND: int = 72
    """Runs when a flashbang is about to blind a player. Pre only.

    Note: `SUPERCEDE`: the player is not blinded.
    AMXX: Ham_CS_Player_Blind
    """
    ENTITY_SOUND: int = 73
    """Runs when an entity makes a sound. Both phases, default pre.

    Note: `SUPERCEDE` in pre silences it and the post phase. `only=` takes class names of the
        entities that make the sound. A path like `weapons/ak47-1.wav` raises `ValueError`. Compare
        `ev.sample` for that.
    AMXX: FM_EmitSound
    """
    ENG_EMIT_SOUND: int = 100
    """Runs when a plugin makes an entity play a sound. Pre only.

    Note: Only sounds of plugins; use `ENTITY_SOUND` for all sounds. `SUPERCEDE` stops it.
    AMXX: FM_EmitSound
    """
    ENG_SEND_USERMSG: int = 101
    """Runs when a plugin sends a custom user message. Pre only.

    Note: `SUPERCEDE` stops it.
    """
    ENG_CLIENT_PRINT: int = 102
    """Runs when a plugin prints a console line to a client. Pre only.

    Note: Not for the game's own prints. `SUPERCEDE` stops it.
    AMXX: FM_ClientPrintf
    """
    ENG_CENTER_PRINT: int = 103
    """Runs when a plugin prints in the middle of the screen. Pre only.

    Note: Not for the game's own messages. `SUPERCEDE` stops it.
    """
    ENG_CREATE_ENTITY: int = 104
    """Runs when a plugin creates an entity. Both phases, default pre.

    Note: `SUPERCEDE` in pre: no entity is made. In post `ev.arg0` is its index.
    AMXX: FM_CreateNamedEntity
    """
    ENG_REMOVE_ENTITY: int = 105
    """Runs when a plugin removes an entity. Pre only.

    Note: `SUPERCEDE` keeps the entity.
    AMXX: FM_RemoveEntity
    """
    ENG_KICK: int = 106
    """Runs when a plugin or a config line of a plugin kicks a player. Pre only.

    Note: `SUPERCEDE` stops the kick.
    """
    ENG_CHANGE_LEVEL: int = 107
    """Runs when a plugin or a config line of a plugin changes the map. Pre only.

    Note: Not for the map change of the game itself. `SUPERCEDE` stops it.
    AMXX: FM_ChangeLevel
    """


class Armor:
    """Holds the kinds of armor for `player.set_armor` and `player.armor_kind`.

    Example:
        player.set_armor(100, Armor.KEVLAR)
    """

    NONE: int = 0
    """Holds 0: no armor.

    AMXX: CS_ARMOR_NONE
    """
    KEVLAR: int = 1
    """Holds 1: a vest without helmet.

    AMXX: CS_ARMOR_KEVLAR
    """
    VESTHELM: int = 2
    """Holds 2: vest and helmet.

    AMXX: CS_ARMOR_VESTHELM
    """


class Team:
    """Holds the team numbers that `player.team` gives and `mod.end_round` takes.

    Example:
        if player.team == Team.CT:
            player.chat("You defend")
    """

    UNASSIGNED: int = 0
    """Holds 0: in no team yet.

    AMXX: CS_TEAM_UNASSIGNED
    """
    TERRORIST: int = 1
    """Holds 1: the terrorists.

    AMXX: CS_TEAM_T
    """
    T: int = 1
    """Holds 1, short for `TERRORIST`.

    AMXX: CS_TEAM_T
    """
    CT: int = 2
    """Holds 2: the counter-terrorists.

    AMXX: CS_TEAM_CT
    """
    COUNTER_TERRORIST: int = 2
    """Holds 2, long for `CT`.

    AMXX: CS_TEAM_CT
    """
    SPECTATOR: int = 3
    """Holds 3: the spectators.

    AMXX: CS_TEAM_SPECTATOR
    """
    SPEC: int = 3
    """Holds 3, short for `SPECTATOR`.

    AMXX: CS_TEAM_SPECTATOR
    """


class WeaponId:
    """Holds the weapon numbers of the game, as `weapon_id`, `item_id` and `player.weapon` use them.

    Example:
        ak = player.weapon(WeaponId.AK47)
        if ak:
            ak.reserve = 90
    """

    NONE: int = 0
    """Holds 0, no weapon."""
    P228: int = 1
    """Holds 1, the P228 pistol.

    AMXX: CSW_P228
    """
    GLOCK: int = 2
    """Holds 2, a number the game does not use.

    Note: Use `GLOCK18` for the Glock that players carry.
    """
    SCOUT: int = 3
    """Holds 3, the Scout rifle.

    AMXX: CSW_SCOUT
    """
    HEGRENADE: int = 4
    """Holds 4, the HE grenade.

    AMXX: CSW_HEGRENADE
    """
    XM1014: int = 5
    """Holds 5, the XM1014 shotgun.

    AMXX: CSW_XM1014
    """
    C4: int = 6
    """Holds 6, the bomb.

    AMXX: CSW_C4
    """
    MAC10: int = 7
    """Holds 7, the MAC-10.

    AMXX: CSW_MAC10
    """
    AUG: int = 8
    """Holds 8, the AUG rifle.

    AMXX: CSW_AUG
    """
    SMOKEGRENADE: int = 9
    """Holds 9, the smoke grenade.

    AMXX: CSW_SMOKEGRENADE
    """
    ELITE: int = 10
    """Holds 10, the dual Berettas.

    AMXX: CSW_ELITE
    """
    FIVESEVEN: int = 11
    """Holds 11, the Five-SeveN pistol.

    AMXX: CSW_FIVESEVEN
    """
    UMP45: int = 12
    """Holds 12, the UMP45.

    AMXX: CSW_UMP45
    """
    SG550: int = 13
    """Holds 13, the SG550 auto sniper.

    AMXX: CSW_SG550
    """
    GALIL: int = 14
    """Holds 14, the Galil.

    AMXX: CSW_GALIL
    """
    FAMAS: int = 15
    """Holds 15, the FAMAS.

    AMXX: CSW_FAMAS
    """
    USP: int = 16
    """Holds 16, the USP pistol.

    AMXX: CSW_USP
    """
    GLOCK18: int = 17
    """Holds 17, the Glock.

    AMXX: CSW_GLOCK18
    """
    AWP: int = 18
    """Holds 18, the AWP.

    AMXX: CSW_AWP
    """
    MP5N: int = 19
    """Holds 19, the MP5."""
    MP5NAVY: int = 19
    """Holds 19, the MP5.

    AMXX: CSW_MP5NAVY
    """
    M249: int = 20
    """Holds 20, the M249 machine gun.

    AMXX: CSW_M249
    """
    M3: int = 21
    """Holds 21, the M3 shotgun.

    AMXX: CSW_M3
    """
    M4A1: int = 22
    """Holds 22, the M4A1.

    AMXX: CSW_M4A1
    """
    TMP: int = 23
    """Holds 23, the TMP.

    AMXX: CSW_TMP
    """
    G3SG1: int = 24
    """Holds 24, the G3SG1 auto sniper.

    AMXX: CSW_G3SG1
    """
    FLASHBANG: int = 25
    """Holds 25, the flashbang.

    AMXX: CSW_FLASHBANG
    """
    DEAGLE: int = 26
    """Holds 26, the Desert Eagle.

    AMXX: CSW_DEAGLE
    """
    SG552: int = 27
    """Holds 27, the SG552.

    AMXX: CSW_SG552
    """
    AK47: int = 28
    """Holds 28, the AK-47.

    AMXX: CSW_AK47
    """
    KNIFE: int = 29
    """Holds 29, the knife.

    AMXX: CSW_KNIFE
    """
    P90: int = 30
    """Holds 30, the P90.

    AMXX: CSW_P90
    """
    SHIELD: int = 99
    """Holds 99, the shield.

    Note: `player.weapon` takes 1 to 30 only and raises `ValueError` for this number.
    """
    SHIELDGUN: int = 99
    """Holds 99, the shield.

    Note: `player.weapon` takes 1 to 30 only and raises `ValueError` for this number.
    """


class Button:
    """Holds the bits of the keys a player holds, as in `ev.buttons` and `player.buttons`.

    Example:
        if player.buttons & Button.USE:
            player.print("use is down")
    """

    ATTACK: int = 1 << 0
    """Holds the bit of the primary attack key.

    AMXX: IN_ATTACK
    """
    JUMP: int = 1 << 1
    """Holds the bit of the jump key.

    AMXX: IN_JUMP
    """
    DUCK: int = 1 << 2
    """Holds the bit of the duck key.

    AMXX: IN_DUCK
    """
    FORWARD: int = 1 << 3
    """Holds the bit of the move forward key.

    AMXX: IN_FORWARD
    """
    BACK: int = 1 << 4
    """Holds the bit of the move back key.

    AMXX: IN_BACK
    """
    USE: int = 1 << 5
    """Holds the bit of the use key.

    AMXX: IN_USE
    """
    CANCEL: int = 1 << 6
    """Holds the bit of the cancel key.

    AMXX: IN_CANCEL
    """
    LEFT: int = 1 << 7
    """Holds the bit of the turn left key.

    AMXX: IN_LEFT
    """
    RIGHT: int = 1 << 8
    """Holds the bit of the turn right key.

    AMXX: IN_RIGHT
    """
    MOVELEFT: int = 1 << 9
    """Holds the bit of the strafe left key.

    AMXX: IN_MOVELEFT
    """
    MOVERIGHT: int = 1 << 10
    """Holds the bit of the strafe right key.

    AMXX: IN_MOVERIGHT
    """
    ATTACK2: int = 1 << 11
    """Holds the bit of the secondary attack key.

    AMXX: IN_ATTACK2
    """
    RUN: int = 1 << 12
    """Holds the bit of the run key.

    AMXX: IN_RUN
    """
    RELOAD: int = 1 << 13
    """Holds the bit of the reload key.

    AMXX: IN_RELOAD
    """


class RenderFx:
    """Holds the render effects for `player.set_rendering` and the field `renderfx`.

    Example:
        player.set_rendering(RenderFx.GLOW_SHELL, (255, 0, 0), RenderMode.NORMAL, 16)
    """

    NONE: int = 0
    """Holds 0: no effect.

    AMXX: kRenderFxNone
    """
    PULSE_SLOW: int = 1
    """Holds 1: slow pulsing.

    AMXX: kRenderFxPulseSlow
    """
    PULSE_FAST: int = 2
    """Holds 2: fast pulsing.

    AMXX: kRenderFxPulseFast
    """
    HOLOGRAM: int = 16
    """Holds 16: a flickering hologram effect.

    AMXX: kRenderFxHologram
    """
    GLOW_SHELL: int = 19
    """Holds 19: a colored glow around the model.

    AMXX: kRenderFxGlowShell
    """


class RenderMode:
    """Holds the render modes for `player.set_rendering` and the field `rendermode`.

    Example:
        player.set_rendering(mode=RenderMode.TRANS_ALPHA, amount=60)
    """

    NORMAL: int = 0
    """Holds 0: drawn as usual.

    AMXX: kRenderNormal
    """
    TRANS_COLOR: int = 1
    """Holds 1: see-through, in one color.

    AMXX: kRenderTransColor
    """
    TRANS_TEXTURE: int = 2
    """Holds 2: see-through texture.

    AMXX: kRenderTransTexture
    """
    GLOW: int = 3
    """Holds 3: a glowing sprite.

    AMXX: kRenderGlow
    """
    TRANS_ALPHA: int = 4
    """Holds 4: see-through where the texture has its mask color.

    AMXX: kRenderTransAlpha
    """
    TRANS_ADD: int = 5
    """Holds 5: added to what is behind it.

    AMXX: kRenderTransAdd
    """


class CustomWeapon:
    """Describes a weapon of your own that is made of a weapon of the game. It exists in the game after
    `mod.register_custom_weapon(weapon)`. `Weapon.custom(...)` makes and registers one in a single
    call.

    Note: Creating the object alone changes nothing. Register it, then sell it with
        player.buy_custom_weapon(id).
    Note: Registering after the plugin is loaded needs the permission `weapons` or `entities`.
    Note: Players with the original game see your models and hear your sounds, but their game
        predicts the base weapon. Name, icon, crosshair and kill feed picture stay those of the base
        weapon.
    Example:
        cannon = CustomWeapon("cannon", WeaponId.DEAGLE, "Cannon", damage=2.0, clip=3, price=1500)
        mod.register_custom_weapon(cannon)

        @mod.chat_command("/cannon")
        def buy_cannon(player, args):
            if not player.buy_custom_weapon(cannon.id):
                player.chat(f"{cannon.display_name} costs ${cannon.cost}")
            return HookAction.SUPERCEDE
    AMXX: custom_weapon_add
    """

    id: str
    """Holds the id of the weapon, the same as `id_name`. Cannot be set."""
    id_name: str
    """Holds the id the weapon was made with. Cannot be set."""
    base_weapon: int
    """Holds the number of the game's weapon this one is made of, a `WeaponId`. Cannot be set."""
    display_name: str
    """Holds what the plugin calls the weapon. It is the id when no name was given. Cannot be set.

    Example:
        mod.chat_all(f"New in the shop: {cannon.display_name}")
    """
    damage_mult: float
    """Holds the damage factor against the base weapon. Cannot be set.

    Note: The same number can be read as weapon.damage.
    """
    cost: int
    """Holds the price that `player.buy_custom_weapon` takes, set by `price` or `cost`. Cannot be set.

    Example:
        if player.money >= cannon.cost:
            player.buy_custom_weapon(cannon.id)
    """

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
    ) -> None:
        """Takes the values of the weapon and checks them at once. What is left out is as with the base
        weapon.

        Args:
            id_name: the id of the weapon, 1 to 64 bytes. Also accepted as `id`
            base_weapon: the weapon of the game it is made of, a WeaponId from 1 to 30. Default is
                the AK-47
            display_name: what the plugin calls it. Default is the id
            v_model: model in the owner's hands, like "models/x/v_x.mdl". Default is that of the
                base weapon
            p_model: model as the others see it in the hands. Default is that of the base weapon
            w_model: model on the ground. Default is that of the base weapon
            fire_sound: file under sound/ played by the server for each shot. Default is none
            damage_mult: damage factor, 0 to 100. The same as `damage`, and it wins when both are
                given
            clip_size: rounds in a magazine, 1 to 254. The same as `clip`, and it wins when both are
                given
            deploy_speed_mult: how fast it is drawn, 0.1 to 10. The draw takes 0.75 seconds divided
                by this
            recoil_mult: recoil factor, 0 to 10. The same as `recoil`, and it wins when both are
                given
            knockback: -100 to 100, default 1. From 0 to 1 it is the part of the base weapon's push
                that is left. Above 1 a hit also pushes away by damage * 4 * knockback units per
                second, below 0 it pulls
            cost: price in game money, 0 or more. The same as `price`, which wins when both are
                given
            damage: damage factor against the base weapon, 0 to 100. Default 1.0
            fire_rate: shots in the time the base weapon needs for one, 0.1 to 10. 2.0 is twice as
                fast
            clip: rounds in a magazine, 1 to 254. Default is that of the base weapon
            reserve: spare rounds that come with it, 0 to 254. Default is what the player has
            reload_time: seconds for a reload, 0.1 to 30. Default is that of the base weapon
            recoil: recoil factor, 0 to 10. Default 1.0
            spread: spread factor, 0 to 10. Default 1.0
            speed: how fast the owner runs with it, 1 to 2000 units per second. While zoomed the
                base weapon's speed counts
            price: price in game money, 0 or more. Default 0
            reload_sound: file under sound/ played on reload. Default is none
            deploy_sound: file under sound/ played when it is drawn. Default is none
        Returns:
            The weapon object. A value out of range or an unknown keyword raises ValueError.
        Note: Only id_name, base_weapon and display_name can be given by position.
        Note: A model file that the server does not have is left out without an error.
        Note: Register weapons while the plugin is loaded, so that their files are there when the
            map starts.
        Note: Models need the sequences of the base weapon's models.
        Note: The two pump shotguns load as their base weapon does, whatever reload_time says.
        Example:
            heavy = CustomWeapon(
                "heavy_ak", WeaponId.AK47, "Heavy AK",
                damage=1.5, fire_rate=0.8, clip=20, reserve=60, reload_time=3.0,
                recoil=1.3, spread=0.8, knockback=1.5, speed=200, price=3500,
            )
            mod.register_custom_weapon(heavy)
        AMXX: custom_weapon_add
        """
        ...

    def on_shot(self, func: _F) -> _F:
        """Sets the function that runs after every shot with this weapon.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: A plugin has one on_shot function per weapon id. A second one replaces the first.
        Note: For a knife, a swing and a stab count as a shot.
        Note: The function runs with the next frame at the latest.
        Example:
            @cannon.on_shot
            def shot(player):
                player.center_print(f"{player.weapon().clip} shots left")
        AMXX: custom_weapon_shot
        """
        ...

    def on_hit(self, func: _F) -> _F:
        """Sets the function that runs for every player the weapon hurts.

        Args:
            func: `func(player, victim, damage, hit_group)`: the shooter, the player hit, the damage
                after all factors, and the hit place number. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: A plugin has one on_hit function per weapon id. A second one replaces the first.
        Note: Damage the function does itself, victim.damage(10, player), is not another hit.
        Example:
            @cannon.on_hit
            def hit(player, victim, damage, hit_group):
                player.chat(f"{damage:.0f} damage on {victim.name}")
        AMXX: custom_weapon_dmg
        """
        ...


class _CarriedOrCustom:
    """Stands behind the name `Weapon.custom`. On the class it makes and registers a weapon of your
    own. On a weapon a player carries it is that weapon's custom id.

    Note: The class is only for type checkers. You never write its name in a plugin.
    Example:
        blade = Weapon.custom("blade", WeaponId.KNIFE, "Blade", damage=3.0)

        @blade.on_hit
        def cut(player, victim, damage, hit_group):
            player.health = min(player.health + 10, 100)

        @mod.chat_command("/blade")
        def give_blade(player, args):
            player.buy_custom_weapon("blade")
            return HookAction.SUPERCEDE
    """

    @overload
    def __get__(self, weapon: None, owner: type) -> Callable[..., CustomWeapon]:
        """Gives `Weapon.custom(...)` when read on the class, and the id of the plugin's weapon when
        read on a carried weapon.

        Args:
            weapon: None for `Weapon.custom`, or the carried weapon for `player.weapon().custom`.
                Python passes it
            owner: the class Weapon. Python passes it
        Returns:
            On the class, a function with the arguments of CustomWeapon that returns the
            CustomWeapon, already registered. On a carried weapon, its id as text, or None for a
            weapon of the game.
        Note: The id stays with the weapon when it is dropped and picked up.
        Example:
            pistol = Weapon.custom("zapper", WeaponId.USP, "Zapper", price=700)
            player.buy_custom_weapon(pistol.id)
            held = player.weapon().custom          # "zapper"; None for a weapon of the game
        """
        ...
    @overload
    def __get__(self, weapon: "Weapon", owner: type) -> Optional[str]: ...


class Menu:
    """Builds a menu of numbered lines that a player answers with the number keys. Long menus get
    pages.

    Permission: menus
    Note: The callback is chosen by its number of parameters: (player), (player, info), (player,
        item, info) or (player, menu_id, item, info).
    Note: item is the number of the chosen line from 0, counting all numbered lines, the closed ones
        too, but not blanks and texts.
    Note: Showing another menu of the same plugin, or destroy(), calls no callback.
    Note: The callback is also called when the menu is left: 0. Exit, the end of its time, a menu of
        another plugin or of the game on top of it, or player.close_menu(). Then item is -3 and info
        is "". Check for this.
    Example:
        def chosen(player, item, info):
            if item >= 0:
                player.chat("You chose " + info)

        def open_shop(player):
            Menu("Shop", chosen, items=[("Knife", "knife"), ("AWP", "awp", False)]).show(player)
    AMXX: menu_create, show_menu, register_menucmd
    """

    title: str
    """Holds the title of the menu. Can be set.

    Note: A change counts from the next show.
    Example:
        menu = Menu("Weapons")
        menu.title = "Weapons (" + str(player.money) + "$)"
    AMXX: menu_setprop
    """
    per_page: int
    """Holds how many numbered lines one page has, 0 to 7. Can be set.

    Note: With 0 there is one page without Back and More. Only the first 9 numbered lines can be
        seen and chosen.
    Example:
        menu.per_page = 5
    AMXX: menu_setprop
    """
    allow_exit: bool
    """Holds whether the menu has the line 0. Exit. Can be set.

    Note: Without it key 0 does nothing.
    Example:
        menu.allow_exit = False
    AMXX: menu_setprop
    """
    id: Optional[int]
    """Holds the number the server gave the menu at the last show, None before the first. It cannot be
    set.

    Note: Every show makes a new number. The number before is no longer valid for that player.
    Example:
        menu.add_item("AK-47")
        number = menu.show(player)
        mod.log("menu number", number, menu.id)
    """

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
    ) -> None:
        """Makes a menu. Nothing is sent before show.

        Args:
            title: text above the lines, may hold Color.MENU codes
            callback: function that gets the choice, see the class text. None for a menu that only
                shows
            per_page: numbered lines per page, 0 to 7, default 7. 0 is one page of at most 9 lines
            allow_exit: whether there is a 0. Exit line, default True
            back_label: text of key 8, default "Back"
            next_label: text of key 9, default "More"
            exit_label: text of key 0, default "Exit"
            number_color: Color.MENU code of the key numbers, default red
            items: lines to start with: a text, `(text, info)` or `(text, info, enabled)` each
        Note: mod.menu takes the same arguments.
        Example:
            def chosen(player, item, info):
                if item >= 0:
                    player.chat("You chose " + info)

            def open_shop(player):
                Menu("Shop", chosen, items=[("Knife", "knife"), ("AWP", "awp", False)]).show(player)
        AMXX: menu_create
        """
        ...

    def add_item(self, label: str, info: str = "", enabled: bool = True) -> "Menu":
        """Adds a numbered line that the player can choose.

        Args:
            label: text of the line
            info: text the callback gets. When left out it is the label (not "")
            enabled: False shows the line greyed out and its key does nothing, default True
        Returns:
            The same menu, so calls can be chained.
        Example:
            def picked(player, item, info):
                if item >= 0:
                    player.chat("Line %d: %s" % (item, info))

            menu = Menu("Pick", picked)
            menu.add_item("Red", "r").add_item("Blue").add_item("Gold", "g", enabled=False)
        AMXX: menu_additem
        """
        ...
    def add_blank(self) -> "Menu":
        """Adds an empty line. It has no number.

        Returns:
            The same menu.
        Example:
            menu.add_blank()
        AMXX: menu_addblank, menu_addblank2
        """
        ...
    def add_text(self, label: str) -> "Menu":
        """Adds a line of text without a number.

        Args:
            label: the text
        Returns:
            The same menu.
        Example:
            menu.add_text("Prices change each round")
        AMXX: menu_addtext, menu_addtext2
        """
        ...
    def set_labels(
        self,
        *,
        back: Optional[str] = None,
        next: Optional[str] = None,
        exit: Optional[str] = None,
    ) -> "Menu":
        """Changes the texts of the Back, More and Exit lines. What is left out stays.

        Args:
            back: text of key 8, keyword only
            next: text of key 9, keyword only
            exit: text of key 0, keyword only
        Returns:
            The same menu.
        Example:
            menu.set_labels(back="Previous", next="Next", exit="Close")
        AMXX: menu_setprop
        """
        ...
    def show(self, player: Union["Player", int], page: int = 0, time: int = -1) -> int:
        """Sends the menu to a player. It replaces the menu the player looks at.

        Args:
            player: a Player or a slot number 0 to 31
            page: page to open, from 0, default 0. A page past the end opens the last one
            time: seconds after which the client hides the menu, 1 to 127, default -1 keeps it until
                a key is pressed
        Returns:
            The new menu number, also kept in id.
        Permission: menus
        Note: The player has to be in the game to see it.
        Note: Items added later do not change a menu that is open.
        Note: Cannot be called while the plugin file is loading (RuntimeError).
        Note: When time is over a key does nothing any more, and the callback gets item -3.
        Note: A page over 511 bytes is shared out over more pages, with a warning in the log.
        Example:
            menu.show(player)
        AMXX: menu_display, show_menu
        """
        ...
    def display(self, player: Union["Player", int], page: int = 0, time: int = -1) -> int:
        """Does the same as show.

        Args:
            player: a Player or a slot number 0 to 31
            page: page to open, from 0, default 0. A page past the end opens the last one
            time: seconds after which the client hides the menu, 1 to 127, default -1 keeps it until
                a key is pressed
        Returns:
            The new menu number.
        Permission: menus
        Example:
            menu.display(player.slot, page=0, time=10)
        AMXX: menu_display
        """
        ...
    def destroy(self) -> None:
        """Forgets the menu for everybody who looks at it. Its keys do nothing after this.

        Note: The callback is not called.
        Example:
            menu.destroy()
        AMXX: menu_destroy
        """
        ...


class HostageInfo:
    """Holds what the game knows of one hostage. `entity.hostage()` returns it.

    Note: It is a copy taken at the time of the call. Change the hostage with `set_hostage_leader`,
        `set_hostage_last_use` and `set_hostage_next_use`.
    Note: Reading it needs no permission.
    Note: Times are server times in seconds, comparable with `mod.time`.
    Example:
        h = mod.create_entity("hostage_entity")
        h.spawn()
        info = h.hostage()
        if info.leader is None:
            mod.chat_all(f"Hostage {info.number} waits")
    """

    number: int
    """Holds the number of the hostage in the map, from 1."""
    leader: Optional[Union["Player", "Entity"]]
    """Holds whom the hostage follows, or `None` if it follows nobody."""
    last_use: float
    """Holds the server time at which the hostage was used last. It is -1.0 on a new hostage."""
    next_use: float
    """Holds the server time before which a player cannot use the hostage."""


class ArmouryInfo:
    """Holds what an `armoury_entity` of the map gives and how many of it are left. `entity.armoury()`
    returns it.

    Note: Change it with `entity.set_armoury(item, count)`.
    Note: Reading it needs no permission.
    Example:
        a = mod.create_entity("armoury_entity")
        a.spawn()
        a.set_armoury(WeaponId.AWP, 2)
        info = a.armoury()
        print(info.item, info.count)
    """

    item: int
    """Holds the item number of what lies there: a `WeaponId`, 31 for kevlar or 32 for kevlar and
    helmet.
    """
    count: int
    """Holds how many are left."""


class BoxWeapon:
    """Holds the first weapon in a `weaponbox`, the box that a dropped weapon lies in.
    `entity.box_weapon()` returns it, or `None` for an empty box.

    Note: Reading it needs no permission.
    Example:
        for box in mod.entities_in_sphere(player.origin, 1000, "weaponbox"):
            held = box.box_weapon()
            if held:
                mod.chat_all(f"Weapon {held.id} with {held.clip} rounds")
    """

    id: int
    """Holds the `WeaponId` of the weapon."""
    clip: int
    """Holds the rounds in its clip."""


class ItemInfo:
    """Holds what the game knows of a weapon or a piece of equipment. `mod.item(number_or_name)`
    returns it.

    Note: The values are the tables of the game. A plugin cannot change them.
    Note: `price`, `clip_price`, `clip_bought`, `clip` and `reserve` are 0 for what is no gun,
        grenades and armor included.
    Example:
        ak = mod.item("ak47")
        print(ak.price, ak.clip, ak.reserve, ak.ammo)
    AMXX: get_weaponname, cs_get_item_id, cs_get_weapon_info
    """

    id: int
    """Holds the item number. For a weapon it is its `WeaponId`."""
    name: str
    """Holds the class of its entity, such as `weapon_ak47`. It is empty for night vision and ammo.
    """
    alias: str
    """Holds the name of its buy command, such as `ak47`. It is empty for what is not sold."""
    other_alias: str
    """Holds the second name of the buy command, such as `cv47`, or an empty string."""
    kind: str
    """Holds the kind: `pistol`, `grenade`, `smg`, `shotgun`, `machinegun`, `rifle`, `sniper`, `knife`,
    `c4`, `shield` or `equipment`.
    """
    price: int
    """Holds the price in dollars."""
    clip_price: int
    """Holds the price of one bought clip in dollars."""
    clip_bought: int
    """Holds how many rounds one bought clip gives."""
    clip: int
    """Holds how many rounds the clip of the weapon takes."""
    reserve: int
    """Holds the most rounds a player carries for it outside the clip."""
    ammo: str
    """Holds the name of its ammo, such as `762Nato`, or an empty string."""
    slot: int
    """Holds the column of the weapon list on the HUD, from 0 (primary weapons)."""
    position: int
    """Holds the place inside that column of the weapon list."""
    weight: int
    """Holds the weight the game compares when it picks the weapon to switch to."""
    flags: int
    """Holds the item flags of the game as bits."""


class PluginInfo:
    """Holds the description of one plugin of the server, in any language. `mod.plugins()` returns a
    list of them.

    Example:
        for p in mod.plugins():
            mod.chat_all(f"{p.title} {p.version} ({p.language}): {p.status}")
    AMXX: get_plugin
    """

    id: str
    """Holds the id of the plugin, or the file name of an AMX Mod X plugin."""
    title: str
    """Holds the name the plugin gave itself."""
    version: str
    """Holds the version text."""
    language: str
    """Holds `python`, `rust`, `c++`, `go` or `amxx`."""
    status: str
    """Holds `running`, `paused`, `stopped` or `error`."""
    cvars: list[str]
    """Holds the names of the cvars the plugin made. `mod.get_cvar` says more about each."""


class OpenMenu:
    """Holds which menu a player looks at. `player.open_menu` returns it, or `None` without a menu.

    Note: Reading `player.open_menu` needs the permission `menus`.
    Example:
        shown = player.open_menu
        if shown and shown.plugin is None:
            print("a menu of the game:", shown.title)
    AMXX: get_user_menu, player_menu_info
    """

    plugin: Optional[str]
    """Holds the id of the plugin that shows the menu, the file name of an AMX Mod X plugin, or `None`
    for a menu of the game.
    """
    title: str
    """Holds the title of a plugin's menu. For a menu of the game it is `team`, `class`, `buy`,
    `buy_pistol`, `buy_shotgun`, `buy_smg`, `buy_rifle`, `buy_machinegun`, `buy_item`, `buy_window`,
    `radio1`, `radio2` or `radio3`.
    """
    page: int
    """Holds the page shown, from 0."""


# One class per topic and kind of object, so that each topic is in one place; `Mod`, `Player` and
# `Entity` are made of them.

class Cvar:
    """Stands for one cvar of the server. `mod.register_cvar` and `mod.get_cvar` give such objects.

    Note: While the plugin is loaded, `value` is the default given to register_cvar. default,
        description, flags, min and max raise RuntimeError then, and so does mod.get_cvar.
    Note: `from cs16 import Cvar` is for type hints. Only `mod.register_cvar` and `mod.get_cvar`
        make one.
    Example:
        boost = mod.register_cvar("jump_boost", 300, "how high the boost throws", min=100, max=900)

        @mod.chat_command("/boost")
        def use_boost(player, args):
            x, y, z = player.velocity
            player.velocity = (x, y, boost.float)
            return HookAction.SUPERCEDE
    AMXX: register_cvar, create_cvar, get_cvar_pointer
    """

    name: str
    """Holds the name of the cvar in small letters. Cannot be set."""
    value: str
    """Holds the value now, as text. Cannot be set here, use `set`.

    Note: Reading it costs no call of the server.
    AMXX: get_pcvar_string
    """
    float: "builtins.float"
    """Holds the value as a number with a fraction. Text that is no number gives 0.0. Cannot be set.

    AMXX: get_pcvar_float
    """
    int: "builtins.int"
    """Holds the value as a whole number, cut off at the point. Cannot be set.

    AMXX: get_pcvar_num
    """
    bool: "builtins.bool"
    """Holds True when the whole number part of the value is not 0. Cannot be set.

    Note: A value of 0.5 is False.
    Example:
        friendly = mod.get_cvar("mp_friendlyfire")
        if not friendly.bool:
            mod.chat_all("Friendly fire is off")
    AMXX: get_pcvar_bool
    """
    default: str
    """Holds the value the cvar was made with, as text. Cannot be set.

    Permission: cvars
    Example:
        boost.set(boost.default)
    """
    description: str
    """Holds the help text the cvar was registered with. Cannot be set.

    Permission: cvars
    Example:
        player.chat(f"{boost.name}: {boost.description}")
    """
    flags: "builtins.int"
    """Holds the FCVAR_* bits of the cvar. Change them with set_flags, add_flags and remove_flags.

    Permission: cvars
    AMXX: get_pcvar_flags
    """
    min: Optional["builtins.float"]
    """Holds the lower limit, or None when there is none. Change it with set_bounds.

    Permission: cvars
    AMXX: get_pcvar_bounds
    """
    max: Optional["builtins.float"]
    """Holds the upper limit, or None when there is none. Change it with set_bounds.

    Permission: cvars
    AMXX: get_pcvar_bounds
    """

    def set(self, value: Any) -> None:
        """Sets the value at once.

        Args:
            value: the new value. It is stored as text. True becomes 1, False 0, None an empty text
        Permission: cvars
        Note: A number outside the limits becomes the limit, and then reads like "900.0".
        Example:
            boost.set(5000)
        AMXX: set_pcvar_string, set_pcvar_num, set_pcvar_float
        """
        ...
    def set_bounds(
        self, min: Optional["builtins.float"] = None, max: Optional["builtins.float"] = None
    ) -> None:
        """Sets both limits of the value. A side you leave out has no limit afterwards.

        Args:
            min: lowest number allowed, or None for no limit
            max: highest number allowed, or None for no limit
        Permission: cvars
        Note: min above max raises ValueError.
        Note: The limits go when the plugin is unloaded.
        Example:
            boost.set_bounds(max=600)        # no lower limit any more
        AMXX: set_pcvar_bounds
        """
        ...
    def set_flags(self, flags: "builtins.int") -> "builtins.bool":
        """Replaces the flags of the cvar.

        Args:
            flags: FCVAR_* bits as a number
        Returns:
            True when done, False for a cvar whose flags no plugin may change, like sv_cheats.
        Permission: cvars
        Note: Only the plugin that made a cvar can protect it (flag 32). Anything else raises
            ValueError.
        Example:
            boost.set_flags(4)               # FCVAR_SERVER
        AMXX: set_pcvar_flags
        """
        ...
    def add_flags(self, flags: "builtins.int") -> "builtins.bool":
        """Adds flags to those the cvar has.

        Args:
            flags: FCVAR_* bits to add
        Returns:
            True when done, False for a cvar whose flags no plugin may change.
        Permission: cvars
        Example:
            boost.add_flags(4)
        AMXX: set_pcvar_flags
        """
        ...
    def remove_flags(self, flags: "builtins.int") -> "builtins.bool":
        """Takes flags away from the cvar.

        Args:
            flags: FCVAR_* bits to remove
        Returns:
            True when done, False for a cvar whose flags no plugin may change.
        Permission: cvars
        Example:
            boost.remove_flags(4)
        AMXX: set_pcvar_flags
        """
        ...
    def on_change(self, func: Callable[[str, str, str], Any]) -> "builtins.int":
        """Runs a function whenever the value becomes another one.

        Args:
            func: `func(name, old, new)`, all three as text
        Returns:
            A number that `off_change` takes.
        Permission: cvars
        Note: It is not a decorator: pass the function.
        Note: The function runs with the next frame.
        Example:
            def changed(name, old, new):
                mod.chat_all(f"{name} is now {new}")

            watch = boost.on_change(changed)
        AMXX: hook_cvar_change
        """
        ...
    def off_change(self, watch: "builtins.int") -> "builtins.bool":
        """Ends a watch that `on_change` started.

        Args:
            watch: the number `on_change` gave
        Returns:
            True when there was such a watch, else False.
        Permission: cvars
        Example:
            boost.off_change(watch)
        AMXX: disable_cvar_hook
        """
        ...


class Trace:
    """Holds what a trace hit, as `mod.trace_line` and `mod.trace_hull` give it.

    Permission: traces
    Note: A trace that starts inside a player or a box says `start_solid` and names it. Pass
        `skip=player` to trace from a player.
    Example:
        x, y, z = player.origin
        hit = mod.trace_line(player.origin, (x, y, z - 500), skip=player)
        if hit.fraction < 1.0:
            mod.log(hit.end)
    AMXX: engfunc(EngFunc_TraceLine), get_tr2
    """

    fraction: float
    """Holds how far the trace came: 1.0 is the whole way, 0.5 is half of it.

    AMXX: TR_flFraction
    """
    end: Vec3
    """Holds the point where the trace stopped, in map units.

    AMXX: TR_vecEndPos
    """
    normal: Vec3
    """Holds the direction that points out of the surface that was hit; all zeros when nothing was hit.

    AMXX: TR_vecPlaneNormal
    """
    entity: Optional["Entity"]
    """Holds the entity that was hit; the world is entity 0, and `None` means nothing was hit.

    AMXX: TR_pHit
    """
    hitgroup: int
    """Holds the body part that was hit: 0 generic, 1 head, 2 chest, 3 stomach, 4 left arm, 5 right
    arm, 6 left leg, 7 right leg, 8 shield.

    AMXX: TR_iHitgroup
    """
    all_solid: bool
    """Holds True when the whole line is inside something solid.

    AMXX: TR_AllSolid
    """
    start_solid: bool
    """Holds True when the line starts inside something solid.

    AMXX: TR_StartSolid
    """


class _ModEntities:
    """Makes, finds and traces things in the world. These are functions of the object `mod`."""

    def create_entity(self, classname: str) -> Optional["Entity"]:
        """Makes a new entity of a class. Set its fields and then call `spawn()` on it.

        Args:
            classname: class of the game, such as `info_target`
        Returns:
            The new `Entity`, or `None` if another plugin forbids it. While the plugin is loading it
            also returns `None`, and the entity is made when the map starts.
        Permission: entities
        Note: An entity you made stays when the plugin is unloaded unless you call `tie()` on it.
        Example:
            e = mod.create_entity("info_target")
            e.origin = (0, 0, 40)
            e.spawn()
        AMXX: create_entity, cs_create_entity
        """
        ...
    def entities_in_sphere(
        self, origin: Vec3, radius: float, classname: Optional[str] = None
    ) -> list["Entity"]:
        """Finds the entities within a distance of a point.

        Args:
            origin: center, in map units
            radius: distance in map units
            classname: only entities of this class, `None` for all
        Returns:
            A list of `Entity`, empty when there is none. Players are among them when no class is
            given.
        Permission: entities
        Example:
            for near in mod.entities_in_sphere(player.origin, 200, "info_target"):
                near.remove()
        AMXX: find_ent_in_sphere
        """
        ...
    def set_entities(
        self, fields: Sequence[str], rows: Sequence[Sequence[Any]]
    ) -> list["Entity"]:
        """Sets the same fields of many entities in one call. This is much cheaper than setting them
        one after another.

        Args:
            fields: list of field names, such as `origin` and `velocity`
            rows: list of `(entity, value, ...)`, one value for each field in the order of `fields`
        Returns:
            A list of the entities of `rows` that are not there any more. Their rows are skipped.
        Permission: entities
        Example:
            a = mod.create_entity("info_target")
            b = mod.create_entity("info_target")
            gone = mod.set_entities(["origin", "velocity"], [
                (a, (0, 0, 64), (0, 0, 10)),
                (b, (32, 0, 64), (0, 0, 20)),
            ])
        """
        ...
    def trace_line(
        self,
        start: Vec3,
        end: Vec3,
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> Trace:
        """Follows a straight line through the world and says what it hits first.

        Args:
            start: where the line begins
            end: where the line ends
            ignore: 0 hits everything, 1 passes through players and everything else that is no
                brush, 2 traces as a missile flies. 0 by default
            skip: one entity or player the line passes through, `None` for none
        Returns:
            A `Trace`. `fraction` is 1.0 when nothing was hit and `entity` is then `None`.
        Permission: traces
        Note: Give `skip=player` when the line starts in a player.
        Example:
            eye = player.origin
            down = mod.trace_line(eye, (eye[0], eye[1], eye[2] - 4096), ignore=1, skip=player)
            print("floor at", down.end[2], "fraction", down.fraction)
        AMXX: trace_line
        """
        ...
    def trace_hull(
        self,
        start: Vec3,
        end: Vec3,
        hull: int,
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> Trace:
        """Moves a box the size of a player or a point along a line and says what it hits first.

        Args:
            start: where the middle of the box starts
            end: where it goes
            hull: 0 a point, 1 a standing player, 2 a large monster, 3 a crouched player
            ignore: 0 hits everything, 1 passes through players and everything else that is no
                brush, 2 as a missile. 0 by default
            skip: one entity or player to pass through
        Returns:
            A `Trace`. A `ValueError` for a `hull` that is not 0 to 3.
        Permission: traces
        Example:
            here = player.origin
            room = mod.trace_hull(here, (here[0], here[1], here[2] + 1), 1, skip=player)
            free = not room.start_solid and not room.all_solid
        AMXX: trace_hull
        """
        ...
    def trace_lines(
        self,
        lines: Sequence[tuple[Vec3, Vec3]],
        ignore: int = 0,
        skip: Optional[Union["Entity", "Player", int]] = None,
    ) -> list[Trace]:
        """Traces many lines in one call. This is much cheaper than one call for each line.

        Args:
            lines: list of `(start, end)` pairs
            ignore: as in `trace_line`, for all lines
            skip: one entity or player all lines pass through
        Returns:
            A list of `Trace` in the order of `lines`.
        Permission: traces
        Example:
            o = player.origin
            sides = [(o, (o[0] + dx, o[1] + dy, o[2])) for dx, dy in ((99, 0), (-99, 0), (0, 99), (0, -99))]
            hits = mod.trace_lines(sides, ignore=1, skip=player)
            walls = sum(1 for hit in hits if hit.fraction < 1.0)
        """
    def let_hit(
        self,
        parts: Optional[Sequence[int]] = None,
        attacker: Optional[Union["Player", int]] = None,
        target: Optional[Union["Player", int]] = None,
    ) -> None:
        """Limits which parts of the body shots can hit. A shot that meets a closed part ends there.

        Args:
            parts: list of hit groups that stay open: 0 other, 1 head, 2 chest, 3 stomach, 4 left
                arm, 5 right arm, 6 left leg, 7 right leg. `None` opens all, `[]` closes all
            attacker: the player who shoots, `None` for every player
            target: the player who is shot at, `None` for every player
        Permission: entities
        Note: With both `attacker` and `target` left out the rule also counts for players who join
            later.
        Note: Rules of a player end when the player leaves. All rules end with the map and with the
            plugin.
        Note: The last rule of a plugin that fits counts. A shot hits only what the rules of every
            plugin allow.
        Example:
            mod.let_hit([1])          # only headshots, for everybody
            open_parts = player.can_hit(enemy)
            mod.let_hit()             # everything again
        AMXX: set_user_hitzones
        """
    def radius_damage(
        self,
        origin: Vec3,
        damage: float,
        radius: float,
        attacker: Optional[Union["Entity", "Player", int]] = None,
        inflictor: Optional[Union["Entity", "Player", int]] = None,
        bits: int = 64,
    ) -> None:
        """Hurts everything within a distance, as a grenade does. The damage gets smaller further away,
        walls do not stop it, and it does not cross the surface of water.

        Args:
            origin: center of the blast
            damage: damage at the center, 0 or more
            radius: distance in map units, more than 0
            attacker: who gets the kill, `None` for nobody
            inflictor: the thing that hits, the attacker when left out
            bits: kind of damage, a sum of `DMG_` numbers. 64 (blast) by default
        Permission: entities
        Note: A `ValueError` for a radius of 0 or less and for negative damage.
        Note: Teammates of the attacker are hurt only with `mp_friendlyfire` 1, as by a grenade. The
            attacker is hurt either way.
        Example:
            mod.radius_damage(enemy.origin, 60, 250, attacker=player)
        AMXX: radius_damage
        """
        ...
    def contents_at(self, places: Sequence[Vec3]) -> list[int]:
        """Says what is at each of several places: air, solid, water, slime, lava or sky.

        Args:
            places: list of points
        Returns:
            A list of `CONTENTS_` numbers in the order of `places`: -1 air, -2 solid, -3 water, -4
            slime, -5 lava, -6 sky.
        Permission: traces
        Example:
            feet, high = mod.contents_at([player.origin, (0, 0, 100000)])
            if feet == -3:
                mod.chat_all("Splash")
        AMXX: point_contents
        """
        ...
    def redirect_bullet(self, start: Vec3, direction: Vec3) -> None:
        """Sends the bullet of the hook `bullet` on from another place in another direction. The bullet
        does not hit what it was about to hit and keeps the distance it has left.

        Args:
            start: where the bullet goes on from
            direction: direction, any length except zero
        Permission: weapons
        Note: Works only inside the hook `bullet`, elsewhere it is a `RuntimeError`.
        Note: The hook comes again for what the bullet then hits, at most 8 times.
        Example:
            bounced = []


            @mod.hook("bullet")
            def bounce(ev):
                if ev.entity is None:          # the world
                    mod.redirect_bullet(ev.end, ev.normal)
                    bounced.append(ev.end)
        """
        ...


class Moment:
    """Holds a date and a time as the clock of the server shows it. `mod.now()` returns it.

    Note: The fields are in the local time zone of the server, `unix` is not.
    Example:
        now = mod.now()
        if now.weekday in (0, 6):
            mod.chat_all(f"Happy weekend, it is {now.hour}:{now.minute:02}")
    AMXX: date, time, get_systime
    """

    unix: int
    """Holds the seconds since 1970."""
    year: int
    """Holds the year, such as 2026."""
    month: int
    """Holds the month, 1 to 12."""
    day: int
    """Holds the day of the month, from 1."""
    hour: int
    """Holds the hour, 0 to 23."""
    minute: int
    """Holds the minute, 0 to 59."""
    second: int
    """Holds the second, 0 to 59."""
    weekday: int
    """Holds the day of the week, from 0 for Sunday to 6."""
    yearday: int
    """Holds the day of the year, from 1."""


class _ModClock:
    """Reads the clock of the server and turns times into text and back. These are functions of the
    object `mod`.
    """

    def now(self, at: Optional[int] = None) -> Moment:
        """Gives the date and the time of the server.

        Args:
            at: seconds since 1970 to show instead of the time now, `None` for now
        Returns:
            A `Moment` in the local time zone of the server.
        Note: For measuring time in the game use `mod.time`. This clock is the calendar.
        Example:
            now = mod.now()
            epoch = mod.now(0)
            print(now.year, epoch.year)
        AMXX: get_systime, date, time
        """
        ...
    def format_time(self, format: str, at: Optional[int] = None) -> str:
        """Writes a time as text with the letters of C's `strftime`.

        Args:
            format: such as `%Y-%m-%d %H:%M`
            at: seconds since 1970, `None` for now
        Returns:
            The text in local time. A `ValueError` if the time is no date.
        Example:
            stamp = mod.format_time("%Y-%m-%d %H:%M")
            mod.chat_all("Server time: " + stamp)
        AMXX: format_time, get_time
        """
        ...
    def parse_time(self, text: str, format: str) -> Optional[int]:
        """Reads a time from text.

        Args:
            text: such as `2026-05-01 18:30`
            format: the `strftime` letters that the text follows
        Returns:
            Seconds since 1970, or `None` if the text is no such time. What the text does not say is
            taken from the time now.
        Example:
            at = mod.parse_time("2026-05-01 18:30", "%Y-%m-%d %H:%M")
            assert mod.format_time("%H:%M", at) == "18:30"
            assert mod.parse_time("soon", "%H:%M") is None
        AMXX: parse_time
        """
        ...


class Vault:
    """Keeps texts under names and knows when each was written. All plugins share the vaults, those of
    AMX Mod X too (nvault), and they outlive the server.

    Permission: storage
    Note: Its methods raise RuntimeError while the plugin is loaded. Use them in hooks, commands and
        tasks.
    Example:
        bank = Vault("try_bank")

        @mod.hook("client_put_in_server", phase="post")
        def joined(ev):
            visits = int(bank.get(ev.player.name, "0")) + 1
            bank.set(ev.player.name, str(visits))

        @mod.chat_command("/visits")
        def visits_of(player, args):
            player.chat(f"Visits: {bank.get(player.name, '0')}")
            return HookAction.SUPERCEDE
    AMXX: nvault_open
    """

    def __init__(self, name: str) -> None:
        """Opens the vault with this name. It is created on first use.

        Args:
            name: 1 to 128 bytes, without / \\ : * ? " < > |
        Note: A bad name raises ValueError at the first method call, not here.
        Example:
            seen = Vault("last_seen")
        AMXX: nvault_open
        """
        ...
    def get(self, key: str, default: Any = None) -> Any:
        """Reads the value under a key.

        Args:
            key: 1 to 128 bytes
            default: what comes back when there is no such key. Default None
        Returns:
            The stored text, or `default` as you gave it.
        Permission: storage
        Example:
            word = seen.get(player.name, "never")
        AMXX: nvault_get
        """
        ...
    def set(self, key: str, value: str, keep: bool = False) -> None:
        """Writes a text under a key, with the time of now.

        Args:
            key: 1 to 128 bytes
            value: a text of at most 4000 bytes
            keep: True writes it without a time, so that `prune` leaves it
        Permission: storage
        Note: A number raises ValueError. Write str(number).
        Note: The values of one plugin may take 4 MB and all vaults 15 MB. A write beyond that
            raises ValueError.
        Example:
            seen.set(player.name, "here")
            seen.set("founder", "Ann", keep=True)   # prune leaves it
        AMXX: nvault_set, nvault_pset
        """
        ...
    def remove(self, key: str) -> bool:
        """Deletes a key.

        Args:
            key: 1 to 128 bytes
        Returns:
            False when it was not there.
        Permission: storage
        Example:
            seen.remove("founder")
        AMXX: nvault_remove
        """
        ...
    def keys(self) -> list[str]:
        """Lists the keys of the vault in order.

        Returns:
            A list of texts.
        Permission: storage
        Note: A vault with more than 4096 keys raises ValueError instead of giving a part of them.
        Example:
            for key in seen.keys():
                mod.log(f"{key} = {seen.get(key)}")
        """
        ...
    def written(self, key: str) -> Optional[int]:
        """Says when a value was written.

        Args:
            key: 1 to 128 bytes
        Returns:
            Seconds since 1970, 0 for a value written with keep, None when the key is not there.
        Permission: storage
        Example:
            when = seen.written(player.name)      # seconds since 1970, 0 for keep=True, None if missing
        AMXX: nvault_lookup
        """
        ...
    def touch(self, key: str, at: Optional[int] = None) -> bool:
        """Gives a value the time of now, or another time.

        Args:
            key: 1 to 128 bytes
            at: seconds since 1970. None (default) is now
        Returns:
            False when the key is not there.
        Permission: storage
        Note: A value written with keep gets a time too, and `prune` can then delete it.
        Example:
            seen.touch(player.name, mod.now().unix - 40 * 86400)
        AMXX: nvault_touch
        """
        ...
    def prune(self, before: int) -> int:
        """Deletes the values written before a time. Values written with keep stay.

        Args:
            before: seconds since 1970. Values older than this go
        Returns:
            How many were deleted.
        Permission: storage
        Example:
            gone = seen.prune(mod.now().unix - 30 * 86400)
        AMXX: nvault_prune
        """
        ...


class Stats:
    """Holds what a player did on this map or since their last spawn. `player.stats()`,
    `player.stats_against(other)` and `player.stats_from(other)` return it.

    Note: It is a copy taken at the time of the call.
    Note: Reading needs no permission.
    Example:
        s = player.stats()
        accuracy = 100 * s.hits / s.shots if s.shots else 0
        player.chat(f"{s.kills} kills, {s.headshots} headshots, {accuracy:.0f}% hits")
    AMXX: get_user_stats, get_user_wstats, get_user_rstats
    """

    kills: int
    """Holds the number of kills."""
    deaths: int
    """Holds the number of deaths."""
    headshots: int
    """Holds the number of kills by a shot to the head."""
    teamkills: int
    """Holds the number of kills of the own team."""
    shots: int
    """Holds the number of shots."""
    hits: int
    """Holds the number of hits."""
    damage: int
    """Holds the damage done."""
    body: list[int]
    """Holds a list of 8 hit counts by place: anywhere, head, chest, stomach, left arm, right arm, left
    leg, right leg.
    """
    weapon: int
    """Holds the weapon asked for, or the one used last. It is 0 for none."""


class _ModFiles:
    """Files of the plugin, files of the game, downloads for players, hashes and the server log. These
    are functions of the object `mod`.
    """

    def precache_model(self, file: str) -> None:
        """Adds a model or sprite to what players download and makes it ready to use.

        Args:
            file: `models/...mdl` or `sprites/...spr`, at most 63 bytes
        Note: Call it while the plugin is loading. No permission is needed then.
        Note: A file the server does not have is left out with a line in the log.
        Note: After the map has started a file that is not there yet raises `RuntimeError`: the
            players cannot get it any more.
        Example:
            mod.precache_model("models/v_knife.mdl")
        AMXX: precache_model
        """
        ...
    def precache_generic(self, file: str) -> None:
        """Adds any other file to what players download.

        Args:
            file: path below the game folder, at most 63 bytes
        Note: Call it while the plugin is loading. No permission is needed then.
        Note: A file the server does not have is left out with a line in the log.
        Note: After the map has started a file that is not there yet raises `RuntimeError`: the
            players cannot get it any more.
        Example:
            mod.precache_generic("sound/shop/buy.txt")
        AMXX: precache_generic
        """
        ...

    def read_file(self, path: str) -> Optional[str]:
        """Reads a text file of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
        Returns:
            The text, or `None` if there is no such file.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_file("motd.txt", "Hello")
            assert mod.read_file("motd.txt") == "Hello"
            assert mod.read_file("none.txt") is None
        AMXX: read_file, fopen, fgets
        """
        ...
    def write_file(self, path: str, text: str, append: bool = False) -> None:
        """Writes a text file of the plugin and makes the folders of its path.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
            text: what to write
            append: `True` adds it at the end, `False` (default) replaces the file
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Note: A file has at most 4 MB, all files of a plugin 64 MB and 1024 files and folders.
        Example:
            mod.write_file("log/kills.txt", "one\\n")
            mod.write_file("log/kills.txt", "two\\n", append=True)
            assert mod.read_file("log/kills.txt") == "one\\ntwo\\n"
        AMXX: write_file, fputs
        """
        ...
    def read_binary(
        self, path: str, kind: str = "u8", at: int = 0, count: Optional[int] = None
    ) -> Optional["builtins.list[Union[int, float]]"]:
        """Reads numbers from a binary file of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
            kind: `u8`, `i8`, `u16`, `i16`, `u32`, `i32` or `f32`. `u8` by default, all little
                endian
            at: byte to start at, 0 by default
            count: how many numbers, at most 65536. `None` reads to the end
        Returns:
            A list of numbers, shorter than `count` at the end of the file. `None` if there is no
            such file. A `ValueError` if the whole file holds more than 65536 numbers and no `count`
            is given.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_binary("best.dat", [10, -20, 30], "i16")
            assert mod.read_binary("best.dat", "i16") == [10, -20, 30]
            assert mod.read_binary("best.dat", "i16", at=2, count=1) == [-20]
        AMXX: fread, fread_blocks
        """
        ...
    def write_binary(
        self,
        path: str,
        numbers: Sequence[Union[int, float]],
        kind: str = "u8",
        append: bool = False,
    ) -> None:
        """Writes numbers to a binary file of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
            numbers: list of numbers
            kind: `u8`, `i8`, `u16`, `i16`, `u32`, `i32` or `f32`. `u8` by default, all little
                endian
            append: `True` adds them at the end, `False` (default) replaces the file
        Returns:
            Nothing. A `ValueError` for a number that does not fit the kind.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_binary("floats.dat", [1.5, 2.5], "f32")
            mod.write_binary("floats.dat", [3.0], "f32", append=True)
            assert mod.read_binary("floats.dat", "f32") == [1.5, 2.5, 3.0]
        AMXX: fwrite, fwrite_blocks
        """
        ...
    def read_game_binary(
        self, path: str, kind: str = "u8", at: int = 0, count: Optional[int] = None
    ) -> Optional["builtins.list[Union[int, float]]"]:
        """Reads numbers from a file of the game.

        Args:
            path: path below the game folder, such as `maps/de_dust2.txt`
            kind: `u8`, `i8`, `u16`, `i16`, `u32`, `i32` or `f32`. `u8` by default, all little
                endian
            at: byte to start at, 0 by default
            count: how many numbers, at most 65536. `None` reads to the end
        Returns:
            A list of numbers, or `None` if there is no such file.
        Permission: game_files
        Note: Configuration files, logs, the folders that servers and plugins keep data in, and
            files that may hold passwords are refused with a `ValueError`.
        Example:
            head = mod.read_game_binary("maps/de_dust2.bsp", "i32", count=1)
            if head:
                print("map format", head[0])
        """
        ...
    def delete_file(self, path: str) -> bool:
        """Removes a file or an empty folder of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
        Returns:
            `True` if it was there, else `False`.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_file("tmp.txt", "x")
            assert mod.delete_file("tmp.txt")
            assert not mod.delete_file("tmp.txt")
        AMXX: delete_file, unlink, rmdir
        """
        ...
    def rename_file(self, path: str, to: str) -> bool:
        """Gives a file of the plugin another name. A file that already has the new name is replaced.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
            to: the new path
        Returns:
            `True`, or `False` if there was no such file.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_file("a.txt", "x")
            assert mod.rename_file("a.txt", "b.txt")
            assert mod.read_file("b.txt") == "x"
        AMXX: rename_file
        """
        ...
    def list_files(self, folder: Optional[str] = None) -> Optional[list[str]]:
        """Lists the names in a folder of the plugin, sorted.

        Args:
            folder: folder below the plugin's folder, `None` for the plugin's folder itself
        Returns:
            A list of names, folders with `/` at the end. `None` if there is no such folder.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_file("maps/a.txt", "x")
            assert "maps/" in mod.list_files()
            assert mod.list_files("maps") == ["a.txt"]
        AMXX: open_dir, next_file, read_dir
        """
        ...
    def file_info(self, path: str) -> Optional[tuple[int, int]]:
        """Gives the size and the time of writing of a file of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
        Returns:
            A tuple `(bytes, written)`, `written` in seconds since 1970. `None` if there is no such
            file.
        Permission: files
        Note: A path is relative to the folder `data/plugins/<id>/` of the plugin, with `/` between
            its parts, at most 200 bytes and 8 parts. `..` and absolute paths are refused with a
            `ValueError`.
        Example:
            mod.write_file("i.txt", "abc")
            size, written = mod.file_info("i.txt")
            assert size == 3 and written > 0
        AMXX: file_size, GetFileTime, file_exists
        """
        ...

    def read_game_file(self, path: str) -> Optional[str]:
        """Reads a text file of the game folder, or of `valve` when the game folder does not have it.

        Args:
            path: path below the game folder, such as `maps/de_dust2.txt`
        Returns:
            The text, or `None` if there is no such file.
        Permission: game_files
        Note: Configuration files, logs, the folders that servers and plugins keep data in, and
            files that may hold passwords are refused with a `ValueError`.
        Example:
            text = mod.read_game_file("maps/de_dust2.txt")
            if text:
                print(text.split("\\n")[0])
        """
        ...
    def list_game_files(self, folder: Optional[str] = None) -> Optional[list[str]]:
        """Lists the files in a folder of the game that a plugin may read.

        Args:
            folder: such as `maps`, `None` for the game folder
        Returns:
            A list of names, folders with `/` at the end. `None` if there is no such folder.
        Permission: game_files
        Note: Configuration files, logs, the folders that servers and plugins keep data in, and
            files that may hold passwords are refused with a `ValueError`.
        Example:
            maps = [n[:-4] for n in mod.list_game_files("maps") or [] if n.endswith(".bsp")]
        """
        ...
    def game_file_info(self, path: str) -> Optional[tuple[int, int]]:
        """Gives the size and the time of writing of a file of the game.

        Args:
            path: path below the game folder, such as `maps/de_dust2.txt`
        Returns:
            A tuple `(bytes, written)`, or `None` if the file is not there.
        Permission: game_files
        Note: Configuration files, logs, the folders that servers and plugins keep data in, and
            files that may hold passwords are refused with a `ValueError`.
        Example:
            info = mod.game_file_info("maps/de_dust2.bsp")
            if info:
                print(info[0], "bytes")
        """
        ...


    def hash(self, text: str, kind: str = "sha256") -> str:
        """Gives the hash of a text in hexadecimal digits.

        Args:
            text: what to hash
            kind: `crc32`, `md5`, `sha1`, `sha256`, `sha3_224`, `sha3_256`, `sha3_384`, `sha3_512`,
                `keccak_224`, `keccak_256`, `keccak_384` or `keccak_512`. `sha256` by default
        Returns:
            The hash as text. A `ValueError` for an unknown kind.
        Note: Needs no permission.
        Example:
            assert mod.hash("abc", "md5") == "900150983cd24fb0d6963f7d28e17f72"
            print(mod.hash("abc"))
        AMXX: hash_string, md5
        """
        ...
    def hash_file(self, path: str, kind: str = "sha256") -> Optional[str]:
        """Gives the hash of a file of the plugin.

        Args:
            path: path below the plugin's folder, such as `scores.txt` or `maps/de_dust2.txt`
            kind: `crc32`, `md5`, `sha1`, `sha256`, `sha3_224`, `sha3_256`, `sha3_384`, `sha3_512`,
                `keccak_224`, `keccak_256`, `keccak_384` or `keccak_512`. `sha256` by default
        Returns:
            The hash as text, or `None` if there is no such file.
        Permission: files
        Example:
            mod.write_file("h.txt", "abc")
            assert mod.hash_file("h.txt", "md5") == mod.hash("abc", "md5")
            assert mod.hash_file("no.txt") is None
        AMXX: hash_file, md5_file
        """
        ...
    def hash_game_file(self, path: str, kind: str = "sha256") -> Optional[str]:
        """Gives the hash of a file of the game of at most 64 MB.

        Args:
            path: path below the game folder, such as `maps/de_dust2.txt`
            kind: `crc32`, `md5`, `sha1`, `sha256`, `sha3_224`, `sha3_256`, `sha3_384`, `sha3_512`,
                `keccak_224`, `keccak_256`, `keccak_384` or `keccak_512`. `sha256` by default
        Returns:
            The hash as text, or `None` if there is no such file.
        Permission: game_files
        Note: Configuration files, logs, the folders that servers and plugins keep data in, and
            files that may hold passwords are refused with a `ValueError`.
        Example:
            print(mod.hash_game_file("maps/de_dust2.bsp", "md5"))
        AMXX: md5_file
        """
        ...

    def log_event(self, text: str) -> None:
        """Writes a line into the log of the server, with date and time.

        Args:
            text: the line
        Permission: files
        Example:
            mod.log_event(f'"{player.name}" bought the golden knife')
        AMXX: log_message, log_amx
        """
        ...


class _ModClients:
    """Admins, client commands, items, plugins and commands. These are functions of the object `mod`.
    """

    def add_admin(
        self, auth: str, access: str, password: str = "", account: str = ""
    ) -> None:
        """Adds an admin, as one line of `users.ini` does. An admin with the same `auth` is replaced.

        Args:
            auth: name, SteamID or address of the player, 1 to 64 bytes
            access: access letters from `a` to `z`
            password: password of the account, empty by default
            account: account letters of `users.ini`: `a`, `b`, `c`, `d`, `e`, `k`. Empty by default,
                which matches by name
        Permission: admins
        Note: It counts when the player joins.
        Note: The list lasts as long as the server runs. Nothing is written to a file.
        Note: While the plugin is loading it is done when the map starts.
        Example:
            mod.add_admin("Boss", "abcdefghijklmnopqrstu")
        AMXX: admins_push
        """
        ...

    def flush_admins(self) -> None:
        """Takes every admin off the list, also those from the server's files.

        Permission: admins
        Example:
            mod.flush_admins()
        AMXX: admins_flush
        """
        ...

    def client_cmd(self, player: Optional["Player"], text: str) -> None:
        """Makes a client run a line in its console.

        Args:
            player: who runs it, `None` for everybody
            text: the console line, 1 to 190 bytes
        Permission: client_cmd
        Note: Bots are left out.
        Example:
            mod.client_cmd(None, "spk buttons/bell1.wav")
        AMXX: client_cmd
        """
        ...

    def knives_given(self) -> "builtins.bool":
        """Says whether players get a knife when they spawn.

        Returns:
            `True` or `False`.
        Note: Needs no permission.
        Example:
            assert mod.knives_given()
        """
        ...

    def give_knives(self, yes: "builtins.bool") -> None:
        """Turns the knife that players get at spawn on or off.

        Args:
            yes: `False` stops giving knives
        Permission: entities
        Note: It holds until the map changes.
        Example:
            mod.give_knives(False)
            assert not mod.knives_given()
        """
        ...

    def item(self, item: Union["builtins.int", str]) -> Optional[ItemInfo]:
        """Looks up a weapon or a piece of equipment.

        Args:
            item: item number, or a name such as `ak47`, `weapon_ak47`, `cv47`, `item_kevlar` or
                `vest`
        Returns:
            An `ItemInfo`, or `None` if the game has no such item.
        Note: Needs no permission.
        Example:
            deagle = mod.item("deagle")
            assert deagle.id == WeaponId.DEAGLE and deagle.price == 650
            assert mod.item("banana") is None
        AMXX: cs_get_item_id, get_weaponid
        """
        ...

    def plugins(self) -> "builtins.list[PluginInfo]":
        """Lists the plugins of the server in the order they were loaded, those of AMX Mod X last.

        Returns:
            A list of `PluginInfo`.
        Note: Needs no permission.
        Example:
            running = [p.id for p in mod.plugins() if p.status == "running"]
            assert mod.id in running
        AMXX: get_pluginsnum, get_plugin
        """
        ...

    def commands(self) -> "builtins.list[builtins.list[Any]]":
        """Lists the commands of all plugins.

        Returns:
            A list of `[name, description, flags, console, plugin]`. `console` is 1 for a console
            command and 0 for a chat command.
        Note: Needs no permission.
        Example:
            @mod.chat_command("/cmds", description="List the commands")
            def cmds(player, args):
                for name, description, flags, console, plugin in mod.commands():
                    if not flags and not console:
                        player.chat(f"{name}: {description}")
        AMXX: get_concmd, get_clcmd
        """
        ...

    def find_target(
        self, admin: Optional["Player"], word: str, flags: "builtins.int" = 1
    ) -> Optional["Player"]:
        """Finds the one player that a word names: a part of a name, a whole SteamID, or `#` and a
        userid. It works like AMX Mod X's `cmd_target`.

        Args:
            admin: who asks and reads why it failed, `None` for the server console
            word: what the admin typed
            flags: a sum of 1 obey immunity, 2 the admin may target themself despite immunity, 4
                only the living, 8 no bots. 1 by default
        Returns:
            The `Player`, or `None` when none or more than one match, or the flags forbid it.
        Permission: commands
        Example:
            target = mod.find_target(player, "bo", 4)
            if target:
                target.health = 1
        AMXX: cmd_target, find_player
        """
        ...

    def show_activity(self, admin: Optional["Player"], text: str) -> None:
        """Tells the players in the chat what an admin did. The cvar `amx_show_activity` says whether
        the name is shown.

        Args:
            admin: the admin, `None` for the server
            text: what happened
        Permission: messages
        Example:
            mod.show_activity(player, "slapped Bob")
        AMXX: show_activity
        """
        ...


class _ModCvars:
    """Makes and reads cvars. These are functions of the object `mod`."""

    def register_cvar(
        self,
        name: str,
        default: Any = "",
        description: str = "",
        min: Optional[float] = None,
        max: Optional[float] = None,
        flags: int = 0,
    ) -> "Cvar":
        """Makes a cvar of the server. A cvar that exists keeps its value.

        Args:
            name: name of the cvar, without spaces, quotes and semicolons. It is turned to lower
                case
            default: value of a new cvar
            description: what it is for
            min: smallest value, `None` for no limit
            max: largest value, `None` for no limit
            flags: a sum of `FCVAR_` numbers
        Returns:
            A `Cvar`. A `ValueError` if `min` is above `max`.
        Permission: cvars
        Note: A value outside `min` and `max` becomes the limit, whoever sets it.
        Note: Usually called while the plugin is loading.
        Example:
            speed = mod.register_cvar("shop_price", 500, "Price of the medkit", min=0, max=16000)
            assert speed.int == 500
        AMXX: register_cvar, create_cvar
        """
        ...
    def get_cvar(self, name: str) -> Optional["Cvar"]:
        """Gives a cvar of the server or of another plugin.

        Args:
            name: name of the cvar
        Returns:
            A `Cvar`, or `None` if there is no such cvar or it is protected and not yours.
        Permission: cvars
        Note: Reading works without the permission. Only `set` needs it.
        Example:
            gravity = mod.get_cvar("sv_gravity")
            assert gravity.int == 800
            assert mod.get_cvar("no_such_cvar") is None
        AMXX: get_cvar_pointer, cvar_exists, get_cvar_string
        """
        ...


class _ModMap:
    """Changes the map. These are functions of the object `mod`."""

    def set_map_key(self, key: str, value: Optional[str]) -> None:
        """Changes, adds or removes a key of a map entity before it is made.

        Args:
            key: name of the key, such as `origin`
            value: new value, `None` removes the key
        Permission: entities
        Note: Works only inside the hook `map_key_values`, elsewhere it is a `RuntimeError`.
        Note: `classname` cannot be changed.
        Note: An entity has a limited number of keys and a key a limited length. Both are a
            `ValueError`.
        Example:
            @mod.hook("map_key_values")
            def no_fog(ev):
                if ev.keys.get("classname") == "env_fog":
                    mod.set_map_key("density", "0")
        AMXX: DispatchKeyValue, pfn_keyvalue
        """
        ...
    def set_lights(self, pattern: Optional[str], style: int = 0) -> None:
        """Sets the light of the map.

        Args:
            pattern: 1 to 63 letters from `a` (dark) to `z` (bright), one letter for each tenth of a
                second. `None` gives the map its own light back
            style: light style 0 to 63, 0 (default) is the light of the whole map
        Permission: entities
        Example:
            mod.set_lights("b")            # night
            mod.set_lights("amamam")       # flicker
            mod.set_lights(None)
        AMXX: set_lights
        """
        ...


class _ModMessages:
    """Sends and changes network messages. These are functions of the object `mod`."""

    def send_message(
        self,
        name: str,
        values: Sequence[object] = (),
        to: Union["Player", Sequence["Player"], Vec3, None] = None,
        reliable: bool = True,
        heard: bool = False,
        hooks: bool = False,
    ) -> None:
        """Sends a message of the game by its name to the clients, or an engine message: `temp_entity`,
        `weapon_anim`, `room_type` or `intermission`.

        Args:
            name: name of the message
            values: list of numbers and texts. A point gives its three coordinates, the name of a
                precached model gives its number
            to: a player, a list of players, a point for everybody who can see it, or `None` for
                everybody
            reliable: `True` (default) makes sure it arrives
            heard: with a point as `to`: everybody who can hear it
            hooks: `True` lets other plugins hear of it as if the game had sent it
        Returns:
            Nothing. A `ValueError` for an unknown name or values the original client could not
            read.
        Permission: raw_messages
        Example:
            # a screen shake: strength, duration and frequency
            mod.send_message("ScreenShake", [4096 * 4, 4096, 4096], to=player)
        AMXX: message_begin, emessage_begin
        """
        ...
    def set_message_value(self, index: int, value: Union[int, float, str]) -> None:
        """Changes one value of the message in the hook `user_message`, before it is sent.

        Args:
            index: which value, from 0
            value: new number or text, of the same kind as the old one
        Permission: raw_messages
        Note: Works only inside the hook `user_message` before the message is sent, elsewhere it is
            a `RuntimeError`.
        Note: The hook itself needs the permission `messages`.
        Example:
            changed = []


            @mod.hook("user_message", only="RoundTime")
            def longer_clock(ev):
                mod.set_message_value(0, 599)
                changed.append(True)
        AMXX: set_msg_arg_int, set_msg_arg_string
        """
        ...


class Place:
    """Holds one named place of the map. `mod.places()`, `mod.place(id)`, `mod.places_near(point)` and
    `mod.place_in_view(player)` return it.

    Note: A box has only `min` and `max`. A point has `at` and `yaw`, a spawn also `team`, a model
        also `model`. Reading a field its kind does not have raises `AttributeError`.
    Note: It is a copy. Change the place with `mod.change_place`.
    Example:
        shop = mod.add_place("box", "shop", (0, 0, 0), to=(128, 128, 72))
        for place in mod.places(name="shop"):
            print(place.id, place.kind, place.min, place.max)
    """

    id: int
    """Holds the number of the place. The other place functions take it."""
    kind: str
    """Holds `box`, `point`, `spawn` or `model`."""
    name: str
    """Holds the name of the place. Several places can share one."""
    note: str
    """Holds what the place is for, in the words of who made it. It can be empty."""
    min: Vec3
    """Holds the lowest corner of a box.

    Note: Only boxes have it.
    """
    max: Vec3
    """Holds the highest corner of a box.

    Note: Only boxes have it.
    """
    at: Vec3
    """Holds the position of a point, a spawn or a model.

    Note: A box does not have it.
    """
    yaw: float
    """Holds the direction in degrees of a point, a spawn or a model.

    Note: A box does not have it.
    """
    team: str
    """Holds the team of a spawn: `t`, `ct` or an empty string for both.

    Note: Only spawns have it.
    """
    model: str
    """Holds the model file of a place of the kind `model`.

    Note: Only places of the kind `model` have it.
    """


class CallTime:
    """Holds how long one plugin took for one reason in the last whole second. mod.call_times() gives a
    list of them.

    Note: mod.call_times() returns None, not a list, for about the first second after it was first
        asked.
    Note: Needs the permission entities for mod.call_times().
    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """

    plugin: str
    """Holds the id of the plugin.

    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """
    what: str
    """Holds the reason of the calls: the name of a hook, "timer", "command", "menu" or "callback". For
    an AMXX plugin it is the public function.

    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """
    calls: int
    """Holds how many calls there were in that second.

    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """
    ms: float
    """Holds the milliseconds these calls took for each frame, without the time of other plugins they
    set off.

    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """
    worst: float
    """Holds the milliseconds of the longest single call.

    Example:
        @mod.chat_command("/perf")
        def perf(player):
            for row in mod.call_times() or []:
                player.chat("%s %s: %d calls, %.3f ms a frame, worst %.3f ms" % (
                    row.plugin, row.what, row.calls, row.ms, row.worst))
    """


class Test:
    """The object t that a function test_something(t) gets. Run the tests with cs-server --test-plugin
    FILE.

    Note: Every test gets a server of its own with an empty room as the map.
    Note: After the tests the plugin also runs with 32 bots and is loaded again. Any error there
        fails the run.
    Note: A file named NAME_test.py beside NAME.py holds tests in a plugin of its own, which runs
        next to it.
    Note: Times are game seconds and pass much faster than real ones. A test stops after 60 real
        seconds.
    Example:
        def test_the_shop_opens(t):
            ann = t.player("Ann")
            t.say(ann, "/shop")
            t.expect(ann, "Armor")
    """

    def player(self, name: str = "Tester", team: Union[str, int] = "ct", admin: bool = False) -> "Player":
        """Lets a player with an original client join and waits until they can move.

        Args:
            name: 1 to 31 letters, digits, spaces, _ or -, not used yet, default "Tester"
            team: "t", "ct" or "spectator", or a number of Team, default "ct"
            admin: True gives the player all admin flags, default False
        Returns:
            The Player. AssertionError if they cannot join, ValueError for a bad name or team.
        Example:
            ann = t.player("Ann")
            boss = t.player("Boss", team="t", admin=True)
            spec = t.player("Watcher", team="spectator")
            assert ann.alive and boss.admin_flags and not spec.alive
        """
        ...
    def bot(self, team: Union[str, int] = "") -> "Player":
        """Lets a bot join.

        Args:
            team: "t" or "ct", or Team.T or Team.CT, default "" lets the game choose
        Returns:
            The bot as a Player.
        Note: press, say, command, choose, look_at, expect, saw, texts and clear do not work for
            bots.
        Example:
            bot = t.bot("t")
            assert bot.is_bot
        """
        ...
    def wait(self, seconds: float) -> None:
        """Lets the server run for some game time.

        Args:
            seconds: game seconds, 0 or more. At least one frame runs
        Note: What the plugin asked for so far is carried out first. Many actions happen only here
            or at the next call of t.
        Example:
            before = mod.time
            t.wait(2)
            assert mod.time - before > 1.9
        """
        ...
    def wait_until(self, func: Callable[[], Any], seconds: float = 5) -> Any:
        """Runs the server until a function gives a true value.

        Args:
            func: function without arguments
            seconds: longest wait in game seconds, default 5
        Returns:
            The true value the function gave. AssertionError after the time is over.
        Example:
            t.press(ann, "jump")
            t.wait_until(lambda: ann.origin[2] < 37, seconds=3)
        """
        ...
    def say(self, player: "Player", text: str) -> None:
        """Makes a player write a line in the chat.

        Args:
            player: a Player from t.player
            text: the line, without quotes, semicolons and line ends
        Note: Forgets what the player was told before.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Note: Waits if the player wrote less than 0.7 seconds ago, because the game drops such
            lines.
        Example:
            t.say(ann, "/shop")
        """
        ...
    def command(self, player: "Player", line: str) -> None:
        """Makes a player type a line in their console.

        Args:
            player: a Player from t.player
            line: the command line
        Note: Forgets what the player was told before.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            t.command(ann, "hello world")
            t.expect(ann, "hello world")
        """
        ...
    def choose(self, player: "Player", number: int) -> None:
        """Makes a player press a number key in a menu.

        Args:
            player: a Player from t.player
            number: 0 to 9
        Note: Forgets what the player was told before.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            t.choose(ann, 1)
        """
        ...
    def press(self, player: "Player", keys: str, seconds: float = 0.1) -> None:
        """Makes a player hold keys for a time and then let go.

        Args:
            player: a Player from t.player
            keys: one or more of attack, attack2, jump, duck, use, reload, forward, back, left,
                right, with spaces between
            seconds: game seconds to hold, default 0.1
        Note: Forgets what the player was told before.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Note: An unknown key name is a ValueError.
        Example:
            start = ann.origin
            t.press(ann, "forward jump", 0.5)
            assert ann.origin != start
        """
        ...
    def look_at(self, player: "Player", target: Union[Vec3, "Entity", "Player"]) -> None:
        """Turns a player to a place, an entity or another player.

        Args:
            player: a Player from t.player
            target: a position (x, y, z), an Entity or a Player
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            t.look_at(ann, bob)
            t.look_at(ann, (0, 0, 0))
            assert ann.view_angles[0] > 0
        """
        ...
    def expect(self, player: "Player", text: str, seconds: float = 2) -> str:
        """Waits for a line with some text that the player is told.

        Args:
            player: a Player from t.player
            text: a part of the line
            seconds: longest wait in game seconds, default 2
        Returns:
            The first such line. AssertionError with the last lines seen when none comes.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Note: Lines start with what they are: "chat: ", "console: ", "center: ", "hud ", "dhud: ",
            "menu: ". Color codes are taken out.
        Example:
            line = t.expect(ann, "is yours")
            assert line.startswith("chat:")
        """
        ...
    def saw(self, player: "Player", text: str) -> bool:
        """Says whether the player was told a text already. It does not wait.

        Args:
            player: a Player from t.player
            text: a part of the line
        Returns:
            True or False.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            assert t.saw(ann, "Armor is yours")
        """
        ...
    def texts(self, player: "Player") -> list[str]:
        """Gives all lines the player was told since they last did something.

        Args:
            player: a Player from t.player
        Returns:
            A list of texts, with engine messages such as "screen fade" among them.
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            for line in t.texts(ann):
                mod.log(line)
        """
        ...
    def clear(self, player: "Player") -> None:
        """Forgets what the player was told.

        Args:
            player: a Player from t.player
        Note: Works only for players made by t.player, not for bots (ValueError).
        Example:
            t.clear(ann)
            assert t.texts(ann) == []
        """
        ...
    def console(self, line: str) -> str:
        """Types a line in the console of the server.

        Args:
            line: the command line
        Returns:
            The answer of the server as one text.
        Example:
            assert t.console("hello there") == "hello there"
            assert "800" in t.console("sv_gravity")
        """
        ...
    def new_round(self) -> None:
        """Starts the match anew, as sv_restartround 1 does, and waits until players can move.

        Note: Money and scores are as at the start of a match.
        Example:
            ann.money = 16000
            t.new_round()
            assert ann.money == 800
        """
        ...
    def change_map(self, name: str) -> None:
        """Changes the map and waits until all players are on it.

        Args:
            name: map name
        Note: In the empty room any name is taken. With --map and --gamedir the map has to exist.
        Note: After the change the players have no team and are not alive.
        Example:
            t.change_map("other_room")
            assert mod.map_name == "other_room"
        """
        ...


class _ModLooking:
    """Tools for plugin authors. These are functions of the object `mod`."""

    def trace_texture(
        self, start: Vec3, end: Vec3, entity: Optional["Entity"] = None
    ) -> Optional[str]:
        """Gives the name of the texture that a line meets.

        Args:
            start: where the line begins
            end: where the line ends
            entity: an entity with a brush model to look at, `None` for the world
        Returns:
            The texture name as the map calls it, or `None` when the line meets no texture.
        Permission: traces
        Example:
            o = player.origin
            floor = mod.trace_texture(o, (o[0], o[1], o[2] - 200))
            if floor:
                print("standing on", floor)
        AMXX: EF_TraceTexture
        """
        ...
    def call_times(self) -> Optional[list[CallTime]]:
        """Lists how long each plugin takes, the most expensive call first. The server starts measuring
        with the first question.

        Returns:
            `None` for the first second after you start asking, then a list of `CallTime` for the
            last whole second. Measuring stops 5 seconds after the last question.
        Permission: entities
        Example:
            @mod.timer(2.0)
            def show_times():
                for row in (mod.call_times() or [])[:3]:
                    print(row.plugin, row.what, row.calls, row.ms, row.worst)
        """
        ...


class _ModPlaces:
    """Reads and edits the named places of the map, which `/edit` makes in the game. These are
    functions of the object `mod`.
    """

    def places(self, name: Optional[str] = None, kind: Optional[str] = None) -> list[Place]:
        """Lists the places of the map in the order of its file.

        Args:
            name: only places with this name, `None` for all
            kind: only places of this kind: `box`, `point`, `spawn` or `model`
        Returns:
            A list of `Place`, empty when there is none.
        Permission: entities
        Note: The places come from `configs/places/<map>.toml`.
        Example:
            mod.add_place("point", "shop", (0, 0, 40))
            shops = mod.places("shop")
            boxes = mod.places(kind="box")
        """
    def place(self, id: int) -> Optional[Place]:
        """Gives the place with a number.

        Args:
            id: the `id` of a place
        Returns:
            The `Place`, or `None` if there is none with this number.
        Permission: entities
        Example:
            pid = mod.add_place("point", "medkit", (0, 0, 40))
            print(mod.place(pid).name)
            assert mod.place(9999) is None
        """
    def places_near(
        self,
        point: Vec3,
        count: int = 1,
        radius: Optional[float] = None,
        name: Optional[str] = None,
        kind: Optional[str] = None,
    ) -> list[Place]:
        """Lists the places closest to a point, the nearest first.

        Args:
            point: the point to measure from
            count: the most places to return, 1 by default
            radius: only places within this distance in map units, `None` for any distance
            name: only places with this name
            kind: only places of this kind
        Returns:
            A list of at most `count` places. A box that holds the point has the distance 0.
        Permission: entities
        Example:
            mod.add_place("point", "far", (900, 0, 0))
            mod.add_place("point", "near", (50, 0, 0))
            first = mod.places_near((0, 0, 0))[0]
            close = mod.places_near((0, 0, 0), count=5, radius=100)
        """
    def place_in_view(self, player: "Player") -> Optional[Place]:
        """Gives the place that a player looks at.

        Args:
            player: who looks
        Returns:
            The `Place` closest to the line of sight, or `None`. A place in sight comes before one
            behind a wall.
        Permission: traces
        Example:
            seen = mod.place_in_view(player)
            if seen:
                player.chat(f"You look at {seen.name}")
        """
    def add_place(
        self,
        kind: str,
        name: str,
        at: Vec3,
        to: Optional[Vec3] = None,
        yaw: float = 0.0,
        what: str = "",
    ) -> int:
        """Makes a new place on the map.

        Args:
            kind: `box`, `point`, `spawn` or `model`
            name: 1 to 32 letters, digits, `_` and `-`
            at: the position, or one corner of a box
            to: the other corner of a box, only for `box`
            yaw: direction in degrees, -360 to 360
            what: for a spawn the team `t`, `ct` or empty for both. For a model a file below
                `models/` or `sprites/`
        Returns:
            The `id` of the new place. A wrong argument is a `ValueError`.
        Permission: files
        Note: The place is in the file only after `save_places()`.
        Note: A map holds at most 512 places.
        Example:
            zone = mod.add_place("box", "bank", (-64, -64, 0), to=(64, 64, 96))
            spawn = mod.add_place("spawn", "vip", (0, 0, 40), yaw=90, what="ct")
            assert mod.place(spawn).team == "ct"
        """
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
        """Puts other values under the number of a place. The note stays.

        Args:
            id: the place to change
            kind: new kind
            name: new name
            at: new position or corner
            to: other corner of a box
            yaw: direction in degrees
            what: team of a spawn or model file
        Permission: files
        Note: Every value is replaced, the ones you leave out get their defaults.
        Example:
            pid = mod.add_place("point", "shop", (0, 0, 40))
            mod.change_place(pid, "point", "bank", (100, 0, 40), yaw=180)
            assert mod.place(pid).name == "bank"
        """
    def note_place(self, id: int, note: str) -> None:
        """Writes down what a place is for.

        Args:
            id: the place
            note: at most 96 bytes, without control characters, quotes, backslashes and `#`
        Permission: files
        Example:
            pid = mod.add_place("point", "shop", (0, 0, 40))
            mod.note_place(pid, "Where the shop menu opens")
            assert mod.place(pid).note == "Where the shop menu opens"
        """
    def remove_place(self, id: int) -> bool:
        """Takes a place off the map.

        Args:
            id: the place
        Returns:
            `True` if it was there, else `False`.
        Permission: files
        Example:
            pid = mod.add_place("point", "temp", (0, 0, 40))
            assert mod.remove_place(pid)
            assert not mod.remove_place(pid)
        """
        ...
    def save_places(self) -> str:
        """Writes the places of the map to its file.

        Returns:
            The name of the file, without folders. A `ValueError` if the file cannot be written or
            the old one has a mistake.
        Permission: files
        Example:
            mod.add_place("point", "shop", (0, 0, 40))
            if mod.unsaved_places():
                print("saved to", mod.save_places())
        """
    def unsaved_places(self) -> bool:
        """Says whether places were changed since the file was last written.

        Returns:
            `True` or `False`.
        Permission: entities
        Example:
            assert not mod.unsaved_places()
            mod.add_place("point", "shop", (0, 0, 40))
            assert mod.unsaved_places()
        """
        ...
    def places_revision(self) -> int:
        """Gives a number that changes with every change of a place, so a plugin can tell when to read
        the places again.

        Returns:
            An integer.
        Permission: entities
        Example:
            before = mod.places_revision()
            mod.add_place("point", "shop", (0, 0, 40))
            assert mod.places_revision() != before
        """


class Round:
    """Holds the round being played. `mod.round` returns it, and every read of a field asks the server
    again.

    Note: Reading needs no permission.
    Example:
        r = mod.round
        if not r.freeze:
            mod.chat_all(f"Round {r.number}: CT {r.ct_score}, T {r.t_score}, {r.time_left:.0f} s left")
    """

    time_left: float
    """Holds the seconds left on the round clock, never below 0."""
    freeze: bool
    """Holds `True` during the freeze time."""
    number: int
    """Holds the number of the round."""
    ct_score: int
    """Holds the rounds the counter-terrorists have won."""
    t_score: int
    """Holds the rounds the terrorists have won."""
    winner: Optional[int]
    """Holds 1 for the terrorists, 2 for the counter-terrorists or 0 for a draw once the round is over.
    It is `None` while the round is played.
    """
    bomb: Optional[str]
    """Holds `carried`, `dropped`, `planted`, `defused`, `exploded`, or `None` when there is no bomb.
    """


class _ModRound:
    """Holds what a plugin reads about the round and the map. These are attributes of the object `mod`.

    Note: All of them need no permission.
    """

    round: Round
    """Holds the round being played, a `Round`.

    Example:
        mod.chat_all(f"Round {mod.round.number}")
    """
    time_left: int
    """Holds the seconds until `mp_timelimit` ends the map. It is 0 without a limit.

    Example:
        if 0 < mod.time_left < 60:
            mod.chat_all("Last minute of the map")
    AMXX: get_timeleft
    """
    objectives: int
    """Holds what the map has to do, as a sum: 1 bomb, 2 hostages, 4 VIP, 8 escape.

    Example:
        if mod.objectives & 1:
            print("a bomb map")
    """


class _ModWeapons:
    """Weapon functions of the object `mod`."""

    def bomb(self) -> Optional["Entity"]:
        """Gives the planted bomb.

        Returns:
            The `Entity` of the planted C4, or `None` when no bomb is planted.
        Note: Needs no permission. A carried or dropped bomb is not found.
        Example:
            bomb = mod.bomb()
            if bomb:
                mod.chat_all(f"Blows in {bomb.explode_time() - mod.time:.0f} s")
        """
        ...


class Prop:
    """Is a kind of thing in the world, made of a model. It tells who touches and who uses its things,
    and can move them along a curve.

    Permission: entities
    Note: Make the kind while the plugin is loaded. Put things into the world with `add` while the
        map runs.
    Note: A plugin has at most 512 props in the world at once.
    Example:
        crate = Prop("models/w_c4.mdl", solid=True, size=(32, 32, 32))

        @mod.chat_command("/crate")
        def drop(player, args):
            x, y, z = player.origin
            crate.add((x + 100, y, z))
            return HookAction.SUPERCEDE

        @crate.on_use
        def opened(player, box):
            player.add_money(1000)
            box.remove()
    """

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
        """Declares a kind of prop.

        Args:
            model: model file, like "models/w_c4.mdl"
            solid: True stops players. Not while it moves or while somebody is inside it
            falls: True lets it drop to the ground
            size: (width, depth, height) in units, each 1 to 4096. Default (32, 32, 32). The box
                starts at the place of the prop and goes up
            animation: sequence of the model to play, by name or number. Default is the first
            keep: True keeps it when a round starts. Default False: it is removed
            name: tells the kinds of one plugin apart, 1 to 64 bytes. Default is the model file
        Permission: entities
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded. So does
            a second kind with the same name in one plugin. Give it its own `name`.
        Note: A model the server does not have is an error of the plugin in the log when the map
            starts. There is no such prop then, and `add` raises ValueError. --test-plugin runs
            without the files of the game and cannot tell.
        Example:
            backpack = Prop(
                "models/w_backpack.mdl",
                falls=True, size=(32, 32, 16), keep=True, name="bag",
            )
        """
        ...
    def on_touch(self, func: _F) -> _F:
        """Runs a function when a living player begins to touch a prop of this kind.

        Args:
            func: `func(player, entity)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: It runs once when the touch begins, not again while the player stays.
        Example:
            @backpack.on_touch
            def taken(player, bag):
                player.give_item("weapon_hegrenade")
                bag.remove()
        """
        ...
    def on_use(self, func: _F) -> _F:
        """Runs a function when a player presses the use key (E) at a prop of this kind.

        Args:
            func: `func(player, entity)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: The player must be within 64 units and look at it.
        Example:
            lever = Prop("models/w_c4.mdl", name="lever")

            @lever.on_use
            def pulled(player, entity):
                player.chat("You pull the lever")
        """
        ...
    def on_arrive(self, func: _F) -> _F:
        """Runs a function when a `move` of a prop of this kind has ended.

        Args:
            func: `func(entity)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: A move with loop=True never ends.
        Example:
            @crate.on_arrive
            def landed(box):
                mod.chat_all("The crate has arrived")
        """
        ...
    def add(self, at: Sequence[float], yaw: float = 0.0) -> "Entity":
        """Puts one prop into the world.

        Args:
            at: (x, y, z) of the bottom middle of the prop
            yaw: direction in degrees. Default 0
        Returns:
            The new Entity, or None when a plugin was against creating it.
        Permission: entities
        Note: Raises ValueError when the plugin was loaded in the middle of the map and its model
            comes with the next one.
        Example:
            box = crate.add((x + 300, y, z), yaw=90)
        """
        ...
    def all(self) -> list["Entity"]:
        """Lists the props of this kind that are in the world.

        Returns:
            A list of Entity.
        Permission: entities
        Example:
            for one in crate.all():
                mod.log(f"a crate at {one.origin}")
        """
        ...
    def clear(self) -> None:
        """Removes all props of this kind.

        Permission: entities
        Example:
            crate.clear()
        """
        ...
    def animate(
        self, entity: "Entity", animation: Union[str, int], speed: float = 1.0
    ) -> None:
        """Plays a sequence of the model on one prop.

        Args:
            entity: a prop that `add` of this kind gave
            animation: name or number of the sequence
            speed: playback speed, 0 to 10. Default 1.0
        Permission: entities
        Note: A sequence the model lacks raises ValueError, which lists the ones it has.
        Example:
            crate.animate(box, 0, speed=2.0)   # a number or the name of a sequence
        """
        ...
    def move(
        self,
        entity: "Entity",
        points: Sequence[Sequence[float]],
        seconds: float,
        loop: bool = False,
        turn: bool = True,
    ) -> None:
        """Moves one prop along a smooth curve from where it is through the given places, at an even
        speed.

        Args:
            entity: a prop that `add` of this kind gave
            points: one place (x, y, z), or a list of up to 64
            seconds: time for the whole way, 0.05 to 86400
            loop: True goes round and round. Default False
            turn: True (default) turns it to where it goes
        Permission: entities
        Note: A new move replaces the old one.
        Example:
            crate.move(box, [(x + 300, y + 100, z + 50), (x + 300, y + 200, z)], seconds=2)
        """
        ...
    def stop(self, entity: "Entity") -> bool:
        """Ends the move of one prop. It stays where it is, or falls when its kind falls.

        Args:
            entity: a prop that `add` of this kind gave
        Returns:
            False when it did not move.
        Permission: entities
        Example:
            crate.move(box, (x + 300, y, z), seconds=5)
            was_moving = crate.stop(box)     # it stays where it is now
        """
        ...


class Shop:
    """Is a menu of things with prices, which players open with a chat command.

    Permission: menus
    Note: Create the shop and its items while the plugin is loaded.
    Example:
        shop = Shop("Shop", command="/shop")

        @shop.item("100 health", 1500, per_round=1)
        def health(player):
            if player.health >= 100:
                return "You are healthy"
            player.health = 100
    """

    def __init__(
        self,
        title: str = "Shop",
        command: str = "/shop",
        currency: Optional[Tuple[PlayerData, str]] = None,
        dead: bool = False,
    ) -> None:
        """Creates the shop and its command.

        Args:
            title: heading of the menu. The money of the player stands behind it. Default "Shop"
            command: one word of at most 32 bytes for the chat. Default "/shop"
            currency: (data, "field"): pay with a whole number field of PlayerData. Default None:
                game money
            dead: True lets dead players buy too. Default False
        Permission: menus
        Note: Make the PlayerData before the shop that uses it.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded. So does
            a command that another shop of the plugin has.
        Note: A command that another plugin has taken is an error of the plugin in the log when the
            map starts, and --test-plugin fails with it. This shop is not made then.
        Example:
            data = PlayerData(points=10)
            points = Shop("Points", command="/points", currency=(data, "points"), dead=True)

            @points.item("$5000", 2)
            def money(player):
                player.add_money(5000)
        """
        ...
    def item(
        self,
        name: str,
        price: int,
        func: Optional[Callable[["Player"], Any]] = None,
        per_round: int = 0,
        per_map: int = 0,
        team: Optional[Union[str, int]] = None,
        access: Optional[str] = None,
        player_class: Optional["PlayerClass"] = None,
    ) -> Any:
        """Adds a thing to the menu, with the function that hands it out.

        Args:
            name: text in the menu, 1 to 48 bytes, once per shop
            price: 0 to 1000000000
            func: `func(player)`. Leave it out to use `item` as a decorator
            per_round: how often one player may buy it in a round. 0 (default) is any number
            per_map: how often on one map. 0 (default) is any number
            team: "t" or "ct". Default None: both
            access: admin flag letters a buyer needs, like "t". Default None: everybody
            player_class: a PlayerClass of this plugin the buyer must have. Default None
        Returns:
            As a decorator, the function. With `func` given, a number you can ignore.
        Permission: menus
        Note: When the function returns False, 0 or a text, the player gets the price back. A text
            is what they are told. An error in the function gives it back too.
        Note: A shop has at most 200 items.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            @shop.item("Grenade", 500, per_map=5, team="ct")
            def grenade(player):
                player.give_item("weapon_hegrenade")
        """
        ...
    def show(self, player: Union["Player", int]) -> None:
        """Opens the shop menu for a player.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Permission: menus
        Note: The menu appears with the next frame.
        Example:
            shop.show(player)
        """
        ...
    def buy(self, player: Union["Player", int], name: str) -> None:
        """Buys an item for a player, as if they had chosen it in the menu.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            name: the name of the item
        Permission: menus
        Note: It happens with the next frame, with all checks and the price.
        Note: An unknown item name raises ValueError.
        Example:
            shop.buy(player, "100 health")
        """
        ...


class PlayerClass:
    """Describes what a player can take and do, like a zombie or a hero.

    Permission: entities
    Note: Create classes while the plugin is loaded. What you leave out is as in the game.
    Example:
        zombie = PlayerClass("Zombie", health=1500, speed=290, gravity=0.7, model="zombie",
                             knife_damage=60, weapons=[], team="t", menu="/class")

        @zombie.ability("Leap", key="use", cooldown=5)
        def leap(player):
            return player.leap(600, up=300)

        @mod.chat_command("/zombie")
        def be_zombie(player, args):
            zombie.give(player)
            return HookAction.SUPERCEDE
    """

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
        team: Optional[Union[str, int]] = None,
        access: Optional[str] = None,
        knife: Optional[str] = None,
        voice: Optional[float] = None,
    ) -> None:
        """Declares a class of players.

        Args:
            name: 1 to 48 bytes, once per plugin
            health: health and maximum health, 1 to 1000000
            armor: 0 to 999. Above 0 they get vest and helmet, 0 takes armor away
            speed: running speed, 1 to 2000 units per second
            gravity: factor, 0.01 to 10. 1 is normal, 0.5 jumps higher
            model: folder in models/player, or "zombie" for the server's own zombie with claws
            glow: (red, green, blue), each 0 to 255
            knife_damage: damage of each knife hit, 0 to 1000000
            weapons: the weapons they may have besides the knife, a list like ["ak47"] or one text
                with spaces. [] is knife only, and they can buy nothing at all
            keep: True (default): the class stays in the next life
            menu: a chat command that opens a menu of all classes of this plugin with the same
                command
            team: "t" or "ct": only that team can choose it in the menu
            access: admin flag letters needed to choose it in the menu
            knife: model of the knife as the player sees it, like "models/v_claws.mdl"
            voice: pitch of their cries, 1 to 255. 100 is usual and the default, 60 for model
                "zombie". Below 100 they groan too
        Permission: entities
        Note: team and access limit only the menu. `give` works for everybody.
        Note: `weapons` gives nothing: it takes away what is not allowed.
        Note: A model the server does not have gives a warning, and the class works with the usual
            look.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            scout = PlayerClass(
                "Scout", health=80, armor=50, speed=300, weapons=["scout", "deagle"],
                glow=(0, 255, 0), keep=False, menu="/class",
            )
        """
        ...
    def on_begin(self, func: _F) -> _F:
        """Runs a function when a player becomes one of this class.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: It runs with the next frame.
        Example:
            @zombie.on_begin
            def begin(player):
                player.chat("You are a zombie. Press E to leap.")
        """
        ...
    def on_end(self, func: _F) -> _F:
        """Runs a function when a player stops being one of this class.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @zombie.on_end
            def end(player):
                player.chat("You are human again")
        """
        ...
    def on_spawn(self, func: _F) -> _F:
        """Runs a function when a player of this class begins a new life.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @zombie.on_spawn
            def spawned(player):
                player.center_print("Brains!")
        """
        ...
    def ability(
        self,
        name: str,
        func: Optional[Callable[["Player"], Any]] = None,
        key: str = "use",
        cooldown: float = 0.0,
    ) -> Any:
        """Adds something players of the class can do with a key.

        Args:
            name: what the player reads while it is not ready
            func: `func(player)`. Leave it out to use `ability` as a decorator
            key: "use" (default), "reload", "attack2" or "duck"
            cooldown: seconds until it works again, 0 to 3600. Default 0
        Returns:
            As a decorator, the function. With `func` given, a number you can ignore.
        Permission: entities
        Note: It runs when a living player presses the key.
        Note: When the function returns False or 0, the cooldown does not start.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            def shout(player):
                mod.chat_all(f"{player.name} shouts")

            zombie.ability("Shout", shout, key="reload", cooldown=10)
        """
        ...
    def give(self, player: Union["Player", int]) -> None:
        """Makes a player one of this class at once.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Permission: entities
        Note: A dead player has it from the next spawn on. With keep=False it is lost at that spawn.
        Example:
            zombie.give(other)
        """
        ...
    def take(self, player: Union["Player", int]) -> bool:
        """Makes a player as in the game again.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            False when they were not of this class.
        Permission: entities
        Example:
            was_zombie = zombie.take(other)      # False if they were not one
        """
        ...
    def has(self, player: Union["Player", int]) -> bool:
        """Says whether a player is of this class.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            True or False.
        Permission: entities
        Note: It is also False, without an error, when the class could not be made.
        Example:
            if zombie.has(other):
                mod.chat_all(f"{other.name} is a zombie")
        """
        ...
    def players(self) -> list["Player"]:
        """Lists the players of this class.

        Returns:
            A list of Player, dead ones included.
        Permission: entities
        Example:
            names = [player.name for player in zombie.players()]
        """
        ...
    def show(self, player: Union["Player", int]) -> None:
        """Opens the class menu that this class is in. The choice counts from the next life.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Permission: entities
        Note: Raises ValueError for a class without `menu`.
        Example:
            scout.show(player)                    # the menu "/class"
        """
        ...


class GameMode:
    """Runs sides, a countdown, who wins and what happens to the dead. One mode of the server runs at a
    time.

    Permission: entities
    Note: Create the mode and its sides while the plugin is loaded.
    Note: While it runs, rounds end only as the mode says, unless round_ends is True.
    Example:
        seeker = PlayerClass("Seeker", health=200, speed=290, weapons=[])
        mode = GameMode("Hide and seek", countdown=2, time_wins="hiders", infect=True)
        mode.side("hiders", team="ct", text="Nobody has found the hiders!")
        mode.side("seekers", seeker, team="t", first=0.25, text="All are found!")

        @mod.chat_command("/seek")
        def seek(player, args):
            if not mode.stop():
                mode.start()
            return HookAction.SUPERCEDE
    """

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
        """Declares a game mode.

        Args:
            name: 1 to 48 bytes
            countdown: seconds after the freeze time until the sides are made, 0 to 600. Default 10
            time_wins: name of the side that wins when the round time is over. Default None: a draw
            respawn: seconds until the dead come back, 0 to 600. Default 0: never
            respawn_as: name of the side they come back to. Default None: their own
            infect: True: whom a side with `first` would kill joins that side instead. Default False
            last_side_wins: True (default): the round ends when only one side has players left
            auto: True: the mode starts with every map. Default False
            round_ends: True: the game ends rounds as usual too. Default False
        Permission: entities
        Note: With more than one side, nobody can be hurt before the sides are made.
        Note: With infect=True players of one side cannot hurt each other.
        Note: A side name in time_wins or respawn_as that does not exist makes `start` raise
            ValueError.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            arena = GameMode(
                "Arena", countdown=5, respawn=3, respawn_as="greens",
                last_side_wins=False, round_ends=True,
            )
        """
        ...
    def side(
        self,
        name: str,
        player_class: Optional[PlayerClass] = None,
        team: Optional[Union[str, int]] = None,
        first: float = 0,
        text: Optional[str] = None,
        sound: Optional[str] = None,
    ) -> None:
        """Adds a side to the mode.

        Args:
            name: name of the side, once per mode
            player_class: a PlayerClass of this plugin for its players. Default None
            team: "t" or "ct", the team its players are put into, also Team.T or Team.CT. Default
                None: they stay
            first: how many begin on this side: a number up to 32, or a part of all below 1 like
                0.25. 0 (default): everybody else
            text: what all players read when it wins
            sound: file in sound/ ending in .wav that all hear when it wins, like "radio/ctwin.wav"
        Permission: entities
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            arena.side("greens", team="t", text="Greens win", sound="radio/terwin.wav")
            arena.side("boss", scout, team="ct", first=1)
        """
        ...
    def on_round(self, func: _F) -> _F:
        """Runs a function when a new round of the mode starts.

        Args:
            func: `func()`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @mode.on_round
            def new_round():
                mod.chat_all("Seekers are picked soon")
        """
        ...
    def on_countdown(self, func: _F) -> _F:
        """Runs a function for each second of the countdown.

        Args:
            func: `func(seconds_left)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: With such a function the server does not show its own countdown.
        Example:
            @mode.on_countdown
            def counting(seconds_left):
                mod.center_print(f"Hide! {seconds_left}")
        """
        ...
    def on_begin(self, func: _F) -> _F:
        """Runs a function when the countdown is over and the sides are made.

        Args:
            func: `func()`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @mode.on_begin
            def seek_now():
                for player in mode.players("seekers"):
                    player.chat("You seek!")
        """
        ...
    def on_infect(self, func: _F) -> _F:
        """Runs a function when a player is infected.

        Args:
            func: `func(player, by)`: who changed sides and who did it. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @mode.on_infect
            def found(player, by):
                mod.chat_all(f"{by.name} has found {player.name}")
        """
        ...
    def on_end(self, func: _F) -> _F:
        """Runs a function when a round of the mode ends.

        Args:
            func: `func(side)`: the name of the winning side, or None for a draw. Used as a
                decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @mode.on_end
            def over(side):
                mod.chat_all(f"Winner: {side or 'nobody'}")
        """
        ...
    def start(self) -> None:
        """Starts the mode with a new round.

        Permission: entities
        Note: Raises ValueError while another mode runs. Starting a running mode again does nothing.
        Note: The countdown waits until there are at least as many living players as sides.
        Note: With players in only one team the mode waits and begins by itself when the other team
            has one. A line in the console says so.
        Example:
            mode.start()
        """
        ...
    def stop(self) -> bool:
        """Stops the mode and gives the game its rounds back.

        Returns:
            False when it did not run.
        Permission: entities
        Note: The classes the sides gave are taken away.
        Example:
            stopped = mode.stop()            # False if it did not run
        """
        ...
    def running(self) -> bool:
        """Says whether this mode runs.

        Returns:
            True or False.
        Permission: entities
        Example:
            if mode.running():
                mod.chat_all("Hide and seek is on")
        """
        ...
    def win(
        self,
        side: Optional[str] = None,
        text: Optional[str] = None,
        sound: Optional[str] = None,
    ) -> bool:
        """Ends the round with a winner.

        Args:
            side: name of the winning side. Default None: a draw
            text: replaces the text of the side
            sound: replaces the sound of the side, a .wav file in sound/
        Returns:
            False when the round is over already, the first round of the mode has not started, or
            another plugin does not let it end.
        Permission: entities
        Note: Raises ValueError when the mode does not run or has no such side.
        Example:
            mode.win("seekers", text="Time to eat")
        """
        ...
    def put(self, player: Union["Player", int], side: str) -> None:
        """Puts a player on a side, with its team and class.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            side: name of the side
        Permission: entities
        Note: Raises ValueError when the mode does not run or has no such side.
        Example:
            mode.put(hiders[0], "seekers")
        """
        ...
    def side_of(self, player: Union["Player", int]) -> Optional[str]:
        """Says on which side a player is.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            The name of the side, or None before the sides are made or when the mode does not run.
        Permission: entities
        Example:
            side = mode.side_of(player)           # "hiders", "seekers" or None
        """
        ...
    def players(self, side: Optional[str] = None) -> list["Player"]:
        """Lists the living players of a side.

        Args:
            side: name of the side. Default None: all sides
        Returns:
            A list of Player. Empty before the sides are made.
        Permission: entities
        Example:
            hiders = mode.players("hiders")  # the living ones
        """
        ...


class Camera:
    """Lets a player see the map from a point that flies along a curve.

    Permission: entities
    Note: Only the view moves. The body of the player stays in the game.
    Note: Create cameras while the plugin is loaded.
    Example:
        camera = Camera()

        @mod.chat_command("/look")
        def look(player, args):
            if not camera.stop(player):
                x, y, z = player.origin
                way = [(x - 200, y, z + 100), (x, y + 200, z + 100), (x + 200, y, z + 100)]
                camera.fly(player, way, seconds=4, look_at=player.entity)
            return HookAction.SUPERCEDE
    """

    def __init__(self, name: str = "camera") -> None:
        """Declares a camera.

        Args:
            name: tells the cameras of one plugin apart, 1 to 64 bytes. Default "camera"
        Permission: entities
        Note: A second camera in one plugin needs another name.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            intro = Camera("intro")          # a second camera needs another name
        """
        ...
    def on_end(self, func: _F) -> _F:
        """Runs a function when the flight of a player is over.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: It does not run for `stop`, for a flight replaced by a new one, or for loop=True.
        Example:
            @camera.on_end
            def landed(player):
                player.chat("You have your own eyes again")
        """
        ...
    def fly(
        self,
        player: Union["Player", int],
        points: Sequence[Sequence[float]],
        seconds: float,
        look_at: Union[Sequence[float], "Entity", None] = None,
        loop: bool = False,
    ) -> bool:
        """Flies the view of a player along a curve through the places.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            points: one place (x, y, z) to stay at, or a list of up to 64. The flight begins at the
                first
            seconds: time for the whole way, 0.05 to 86400
            look_at: a place, an entity or a player to look at all the time. Default None: it looks
                where it flies
            loop: True flies round and round. Default False
        Returns:
            True when the flight began, False when the server could not create the camera.
        Permission: entities
        Note: Raises ValueError when the plugin was loaded in the middle of the map. It works from
            the next map on.
        Example:
            flying = camera.fly(player, [(x, y, z + 200), (x + 300, y, z + 200)], seconds=1, look_at=(x, y, z))
        """
        ...
    def stop(self, player: Union["Player", int]) -> bool:
        """Gives a player their own view again.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            False when this camera did not fly for them.
        Permission: entities
        Example:
            was_flying = camera.stop(player)      # on_end is not called
        """
        ...


class _PlayerEntities:
    """Gives the entity behind a player. It is part of every `Player`."""

    entity: "Entity"
    """Holds the `Entity` of the player, with all entity fields.

    Example:
        player.entity.rendermode = RenderMode.TRANS_ALPHA
        player.entity.renderamt = 60
    """


class _PlayerClients:
    """Client commands and access checks of one player. It is part of every `Player`."""

    def client_cmd(self, text: str) -> None:
        """Makes the client of this player run a line in its console.

        Args:
            text: the console line, 1 to 190 bytes
        Permission: client_cmd
        Note: Nothing happens for a bot.
        Example:
            player.client_cmd("spk buttons/bell1.wav")
        AMXX: client_cmd
        """
        ...

    def run_command(
        self, name: str, arg1: Optional[str] = None, arg2: Optional[str] = None
    ) -> None:
        """Runs a command as if this player had typed it. The game acts on it, other plugins do not
        hear of it.

        Args:
            name: the command, such as `drop`
            arg1: first argument, `None` for none
            arg2: second argument, `None` for none
        Permission: client_cmd
        Example:
            player.run_command("drop")
        AMXX: engclient_cmd
        """
        ...

    def has_access(self, flags: "builtins.int") -> bool:
        """Says whether the player has one of the admin flags. A player who does not is told "You have
        no access to that command".

        Args:
            flags: a sum of `ADMIN_` numbers
        Returns:
            `True` or `False`. With `flags` 0 it is `True`.
        Note: Needs no permission.
        Example:
            if player.has_access(1 << 2):      # flag c, kick
                player.chat("You may kick")
        AMXX: cmd_access, access
        """
        ...


class _PlayerCvars:
    """Asks the client of a player for its settings. It is part of every `Player`."""

    def query_cvar(self, name: str, func: Callable[["Player", str, str], Any]) -> None:
        """Asks the client what one of its cvars is set to. The answer comes later.

        Args:
            name: name of the client cvar, without spaces
            func: called as `func(player, name, value)` when the client answers
        Returns:
            Nothing. A `ValueError` for a bot or a player who is gone.
        Permission: client_cmd
        Example:
            def told(who, name, value):
                who.chat(f"{name} is {value}")


            player.query_cvar("cl_lw", told)
        AMXX: query_client_cvar
        """
        ...


class _PlayerFiles:
    """Has no members of its own. It is a part of `Player`."""
    ...


class _PlayerMessages:
    """Has no members of its own. It is a part of `Player`."""
    ...


class _PlayerRound:
    """Has no members of its own. It is a part of `Player`."""
    ...


class Weapon:
    """Holds one weapon that a player carries, as `player.weapon` gives it; every read asks the server.

    Note: Reading needs no permission, writing needs `entities`.
    Note: After the player lost the weapon, reads and writes raise `ValueError`.
    Example:
        w = player.weapon()
        if w:
            player.print(f"{w.clip}/{w.reserve}")
    """

    id: int
    """Holds the `WeaponId` number of the weapon.

    AMXX: cs_get_weapon_id
    """
    clip: int
    """Holds the rounds in the magazine. Can be set.

    Permission: entities
    Note: Any number from 0 up is accepted, also more than the magazine holds.
    Example:
        player.weapon(WeaponId.AK47).clip = 30
    AMXX: cs_get_weapon_ammo, cs_set_weapon_ammo
    """
    reserve: int
    """Holds the spare rounds the player has for this weapon. Can be set.

    Permission: entities
    Example:
        player.weapon(WeaponId.AK47).reserve = 90
    AMXX: cs_get_user_bpammo, cs_set_user_bpammo
    """
    silenced: bool
    """Holds whether the silencer is on. Can be set for the USP and the M4A1.

    Permission: entities
    Note: Setting it on another weapon raises `ValueError`.
    Example:
        player.weapon(WeaponId.USP).silenced = True
    AMXX: cs_get_weapon_silen, cs_set_weapon_silen
    """
    burst: bool
    """Holds whether burst fire is on. Can be set for the Glock and the FAMAS.

    Permission: entities
    Note: Setting it on another weapon raises `ValueError`.
    Example:
        player.weapon(WeaponId.GLOCK18).burst = True
    AMXX: cs_get_weapon_burst, cs_set_weapon_burst
    """
    entity_number: int
    """Holds the number AMX Mod X plugins know this weapon by; it is not an `Entity`."""
    custom: _CarriedOrCustom
    """Holds the id of the plugin's weapon, or `None` for a weapon of the game. Read only.

    Note: `Weapon.custom(id, base, name, ...)` on the class registers a weapon of your own, with the
        arguments of `CustomWeapon`.
    """


class _PlayerWeapons:
    """Weapons of one player. It is part of every `Player`."""

    def buy_custom_weapon(self, id: str) -> bool:
        """Sells the player a weapon of a plugin: takes the price and gives the weapon.

        Args:
            id: the id of a custom weapon
        Returns:
            `True` if the player got it. `False` for the dead and for a player without the money. A
            `ValueError` if there is no weapon with this id.
        Permission: entities
        Example:
            blaster = Weapon.custom("ex_blaster", WeaponId.DEAGLE, "Blaster", price=500)


            @mod.chat_command("/blaster")
            def buy(player, args):
                if not player.buy_custom_weapon(blaster.id):
                    player.chat("Not enough money")
        """
        ...

    def weapon(self, id: Optional["builtins.int"] = None) -> Optional[Weapon]:
        """Gives a weapon the player carries: the one with a number, or the one in the hands.

        Args:
            id: a `WeaponId` from 1 to 30, `None` for the weapon in the hands
        Returns:
            A `Weapon`, or `None` if the player does not carry it. A `ValueError` for a number that
            is not 1 to 30.
        Note: Needs no permission.
        Example:
            held = player.weapon()
            if held:
                held.clip = 30
            assert player.weapon(WeaponId.AWP) is None
        AMXX: get_user_weapon, cs_get_user_weapon_entity
        """
        ...
    def hold_fire(self, seconds: "builtins.float") -> None:
        """Stops the weapon in the hands from doing anything for a time, on the server and in the
        prediction of the player's client.

        Args:
            seconds: how long, at most 60. 0 ends it
        Permission: entities
        Example:
            player.hold_fire(3)
        """
        ...


class _PlayerBots:
    """Orders for bots. These are members of every `Player`, but work only for bots.

    Note: A bot under an order still shoots at enemies it sees.
    Note: An order ends with `bot_free`, with the bot's death, with the round, and when the player
        it is about dies or leaves.
    Note: For a human it is a `ValueError`.
    """

    bot_task: Optional[str]
    """Holds what the bot is doing, `None` for a human. With an order it is `go`, `hold`, `attack` or
    `follow`. Without one it can be `idle`, `hunt`, `fight`, `blind`, `search`, `move`, `fetch`,
    `plant`, `defuse`, `guard`, `escape`, `rescue`, `escort`, `cover`, `ambush`, `dead`, `follow` or
    `hold`.

    Permission: entities
    Example:
        if bot.bot_task == "idle":
            bot.bot_hold()
    """

    def bot_go(self, pos: Vec3) -> bool:
        """Sends a bot to a place, where it stays.

        Args:
            pos: where to go, a point near walkable floor
        Returns:
            `True`, or `False` if the bot is dead or no way leads there. A `ValueError` for a point
            further than 4096 units from the middle of the map on any axis.
        Permission: entities
        Note: A bot under an order still shoots at enemies it sees.
        Note: An order ends with `bot_free`, with the bot's death, with the round, and when the
            player it is about dies or leaves.
        Note: For a human it is a `ValueError`.
        Example:
            if bot.bot_go(player.origin):
                player.chat(f"{bot.name} is coming")
        """
        ...
    def bot_hold(self, pos: Optional[Vec3] = None) -> bool:
        """Makes a bot watch from a place. No noise lures it away.

        Args:
            pos: where to hold, `None` for where it is
        Returns:
            `True`, or `False` if the bot is dead or no way leads there.
        Permission: entities
        Note: A bot under an order still shoots at enemies it sees.
        Note: An order ends with `bot_free`, with the bot's death, with the round, and when the
            player it is about dies or leaves.
        Note: For a human it is a `ValueError`.
        Example:
            assert bot.bot_hold()
            assert bot.bot_task == "hold"
        """
        ...
    def bot_attack(self, target: "Player") -> bool:
        """Sends a bot after a player of the other team until that player is dead.

        Args:
            target: a player of the other team
        Returns:
            `True`, or `False` if the bot or the target is dead. A `ValueError` for a teammate or
            the bot itself.
        Permission: entities
        Note: A bot under an order still shoots at enemies it sees.
        Note: An order ends with `bot_free`, with the bot's death, with the round, and when the
            player it is about dies or leaves.
        Note: For a human it is a `ValueError`.
        Example:
            assert bot.bot_attack(player)
            assert bot.bot_task == "attack"
        """
        ...
    def bot_follow(self, leader: "Player") -> bool:
        """Makes a bot follow a player.

        Args:
            leader: the player to follow
        Returns:
            `True`, or `False` if the bot or the leader is dead. A `ValueError` if the leader is the
            bot itself.
        Permission: entities
        Note: A bot under an order still shoots at enemies it sees.
        Note: An order ends with `bot_free`, with the bot's death, with the round, and when the
            player it is about dies or leaves.
        Note: For a human it is a `ValueError`.
        Example:
            assert bot.bot_follow(player)
            assert bot.bot_task == "follow"
        """
        ...
    def bot_free(self) -> bool:
        """Ends the order of a bot, so it thinks for itself again.

        Returns:
            `True` if it had an order, else `False`.
        Permission: entities
        Note: For a human it is a `ValueError`.
        Example:
            bot.bot_hold()
            assert bot.bot_free()
            assert not bot.bot_free()
        """
        ...
    def bot_buy(self, item: str) -> bool:
        """Makes a bot buy something with its own money in its buy zone. The bot then buys nothing else
        by itself this round.

        Args:
            item: a name of the buy commands, such as `ak47` or `vesthelm`
        Returns:
            `True` if the bot paid for it. A `ValueError` for a name that no buy command has.
        Permission: entities
        Note: For a human it is a `ValueError`.
        Example:
            bot.money = 16000
            paid = bot.bot_buy("ak47")
        """
        ...


class Task:
    """Stands for a function that waits to run. `Scheduler.after`, `every` and `next_frame` give such
    objects.

    Permission: timers
    Note: `from cs16 import Task` is for type hints. Only a Scheduler makes one.
    Example:
        boom = tasks.after(10, count, name="boom")
        if boom.exists():
            boom.change(2)       # now in 2 seconds
        mod.log(f"{boom.left():.0f} seconds left")
        spare = tasks.after(9, count)
        spare.cancel()
    """

    def cancel(self) -> bool:
        """Ends the task, so that it does not run any more.

        Returns:
            False when it has ended already.
        Permission: timers
        Example:
            task.cancel()
        AMXX: remove_task
        """
        ...
    def change(self, seconds: float) -> bool:
        """Makes the task run after this time, and from then on in this distance.

        Args:
            seconds: 0 to 30 days, in seconds
        Returns:
            False when it has ended already.
        Permission: timers
        Example:
            task.change(1)
        AMXX: change_task
        """
        ...
    def exists(self) -> bool:
        """Says whether the task still waits.

        Returns:
            True or False.
        Permission: timers
        Example:
            task.exists()
        AMXX: task_exists
        """
        ...
    def left(self) -> Optional[float]:
        """Says in how many seconds the task runs next.

        Returns:
            Seconds, or None when it has ended.
        Permission: timers
        Example:
            left = task.left()               # None when it has ended
        """
        ...


class Plugin:
    """Calls the functions that another plugin has exported, in any language.

    Permission: rpc
    Note: Arguments go by position. A place arrives as three numbers, a player or entity as its
        number, None as 0.
    Note: Calls raise RuntimeError while the plugin is loaded. A plugin cannot get an answer from
        its own function this way.
    Example:
        physics = Plugin("physics")

        @mod.chat_command("/box")
        def box(player, args):
            try:
                physics.box(player.origin, 32)
            except AttributeError:
                player.chat("The plugin physics is not running")
            return HookAction.SUPERCEDE
    AMXX: callfunc_begin, callfunc_end
    """

    def __init__(self, name: str) -> None:
        """Names the plugin whose functions you call. The functions it offers start with this name and
        a dot.

        Args:
            name: text before the dot, like "physics" for physics.box. Not empty
        Example:
            physics = Plugin("physics")
        """
        ...
    def __getattr__(self, name: str) -> Callable[..., Any]:
        """Makes every name that does not start with `_` a function of the other plugin.

        Args:
            name: the part after the dot of the exported function
        Returns:
            Calling it gives what the other function returns. When no plugin has the function, the
            call raises AttributeError.
        Permission: rpc
        Note: Keyword arguments raise TypeError.
        Example:
            try:
                physics.box(player.origin, 32)
            except AttributeError:
                player.chat("The plugin physics is not running")
        """
        ...


class Scheduler:
    """Runs functions later, once or again and again.

    Permission: timers
    Note: A plugin has at most 512 tasks.
    Note: Tasks end with the map. A task made while the plugin is loaded, without `player`, starts
        again with every map.
    Note: `func` is any function or method, also player.slay or print.
    Note: Without the permission timers Scheduler() raises PermissionError.
    Example:
        tasks = Scheduler()

        @tasks.every(120)
        def tip():
            mod.chat_all("Write /look for a flight")

        @mod.hook("client_put_in_server", phase="post")
        def joined(ev):
            tasks.after(10, greet, player=ev.player)

        def greet(player):
            player.chat(f"Welcome, {player.name}!")
    AMXX: set_task, remove_task
    """

    def after(
        self,
        seconds: float,
        func: Optional[Callable[..., Any]] = None,
        player: Optional[Union["Player", int]] = None,
        name: Optional[str] = None,
        keep: bool = False,
    ) -> Any:
        """Runs a function once after a time.

        Args:
            seconds: 0 to 30 days, in seconds
            func: the function to call. Leave it out to use the method as a decorator
            player: a player the function gets. The task ends when they leave. Default None: no
                argument
            name: a new task with a name replaces the old one with that name
            keep: True: it goes on after a map change with the time that was left
        Returns:
            A Task. As a decorator, the function itself.
        Permission: timers
        Example:
            task = tasks.after(3, count)
        AMXX: set_task
        """
        ...
    def every(
        self,
        seconds: float,
        func: Optional[Callable[..., Any]] = None,
        times: int = 0,
        player: Optional[Union["Player", int]] = None,
        name: Optional[str] = None,
        keep: bool = False,
    ) -> Any:
        """Runs a function again and again, the first time after one interval.

        Args:
            seconds: time between two runs, 0 to 30 days, in seconds
            func: the function to call. Leave it out to use the method as a decorator
            times: how often it runs. 0 (default) is without end
            player: a player the function gets. The task ends when they leave
            name: a new task with a name replaces the old one with that name
            keep: True: it goes on after a map change with the time that was left
        Returns:
            A Task. As a decorator, the function itself.
        Permission: timers
        Example:
            ticks = tasks.every(1, count, times=3, name="ticks")
        AMXX: set_task
        """
        ...
    def next_frame(
        self,
        func: Optional[Callable[..., Any]] = None,
        player: Optional[Union["Player", int]] = None,
    ) -> Any:
        """Runs a function once with the next frame.

        Args:
            func: the function to call. Leave it out to use the method as a decorator
            player: a player the function gets. Default None: no argument
        Returns:
            A Task. As a decorator, the function itself.
        Permission: timers
        Example:
            def give(player):
                player.chat("One frame later")

            tasks.next_frame(give, player=player)
        AMXX: RequestFrame
        """
        ...
    def cancel(self, task: Union[Task, str]) -> bool:
        """Ends a task of this plugin.

        Args:
            task: a Task or its name
        Returns:
            False when there is no such task.
        Permission: timers
        Example:
            cancelled = tasks.cancel("later")     # a name or a Task
        AMXX: remove_task
        """
        ...
    def change(self, task: Union[Task, str], seconds: float) -> bool:
        """Makes a task run after this time, and from then on in this distance.

        Args:
            task: a Task or its name
            seconds: 0 to 30 days, in seconds
        Returns:
            False when there is no such task.
        Permission: timers
        Example:
            tasks.change("ticks", 0.5)
        AMXX: change_task
        """
        ...
    def exists(self, task: Union[Task, str]) -> bool:
        """Says whether a task still waits.

        Args:
            task: a Task or its name
        Returns:
            True or False.
        Permission: timers
        Example:
            if tasks.exists(ticks):
                mod.log("the ticks still run")
        AMXX: task_exists
        """
        ...
    def left(self, task: Union[Task, str]) -> Optional[float]:
        """Says in how many seconds a task runs next.

        Args:
            task: a Task or its name
        Returns:
            Seconds, or None when there is no such task.
        Permission: timers
        Example:
            mod.log(f"next tick in {tasks.left('ticks')} s")
        """
        ...


class Rewind:
    """Turns back the last seconds of the game, for everybody or as a replay for one player.

    Permission: entities
    Note: The server keeps the past from the moment a plugin makes a Rewind. A new round and a new
        map start from 0.
    Note: The game goes back, the variables of your plugin do not.
    Example:
        past = Rewind(20)

        @mod.chat_command("/back")
        def back(player, args):
            seconds = past.back(5, speed=2)
            if seconds is None:
                player.chat("There is nothing to go back to yet")
            else:
                mod.chat_all(f"{player.name} turns back {seconds:.1f} seconds")
            return HookAction.SUPERCEDE
    """

    def __init__(self, seconds: float = 30) -> None:
        """Tells the server how much of the past to keep.

        Args:
            seconds: 0 to 60. Default 30. 0 keeps nothing for this plugin
        Permission: entities
        Note: The server keeps as much as the plugin that asks for the most.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            longer = Rewind(seconds=30)      # the server keeps the longest any plugin asks for
        """
        ...
    def back(self, seconds: float, speed: float = 1) -> Optional[float]:
        """Makes everybody see the game run backwards, then lets it go on from there.

        Args:
            seconds: how far to go back, above 0
            speed: seconds of the past shown per second, 0.1 to 8. Default 1
        Returns:
            How many seconds it goes back, up to half a second more than asked and never more than
            is kept. None when nothing is kept or it is on its way back already.
        Permission: entities
        Example:
            gone = past.back(2)
        """
        ...
    def left(self) -> Optional[float]:
        """Says how many seconds are left on the way back.

        Returns:
            Seconds, or None when the game runs forwards.
        Permission: entities
        Example:
            mod.log(f"{past.left()} seconds to go")
        """
        ...
    def kept(self) -> float:
        """Says how far the game could go back now.

        Returns:
            Seconds.
        Permission: entities
        Example:
            mod.log(f"{past.kept():.1f} seconds are kept")
        """
        ...
    def stop(self) -> bool:
        """Ends the way back early and lets the game go on.

        Returns:
            False when the game was not going back.
        Permission: entities
        Note: `left` gives None right after it.
        Example:
            past.stop()
        """
        ...
    def watch(
        self,
        player: Union["Player", int],
        through: Union["Player", int],
        seconds: float,
        ago: Optional[float] = None,
        speed: float = 1,
    ) -> bool:
        """Shows one player a replay through the eyes of another, while the game goes on for everybody
        else.

        Args:
            player: who watches: a Player or its entity number
            through: whose eyes: a Player or its entity number
            seconds: length of the replay, above 0
            ago: how many seconds before now it begins. Default: `seconds`, so it ends now
            speed: 0.1 to 8. Default 1
        Returns:
            False for a bot, when nothing is kept, or while the game goes back.
        Permission: entities
        Note: Meant for a player who is dead or a spectator. The server does not refuse a living
            one.
        Note: Attack, jump and a respawn end it. It shows nothing from before the last spawn of
            `through`.
        Example:
            shown = past.watch(player, other, seconds=3)      # the last 3 s through the eyes of other
        """
        ...
    def watching(self, player: Union["Player", int]) -> Optional[float]:
        """Says how much of the replay a player still has to see.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            Seconds, or None for a player who sees the present.
        Permission: entities
        Example:
            left = past.watching(player)                  # None for one who sees the present
        """
        ...
    def unwatch(self, player: Union["Player", int]) -> bool:
        """Ends the replay of a player.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            False when they watched none.
        Permission: entities
        Example:
            past.unwatch(player)
        """
        ...


class PlayerData:
    """Keeps values for each player, like points or settings, over maps and server restarts.

    Permission: storage
    Note: Players without an id of their own (bots, a LAN server, the server's own machine) lose the
        values when they leave.
    Example:
        data = PlayerData(points=0, title="rookie")

        @mod.hook("player_killed", phase="post")
        def reward(ev):
            if ev.killer is not None and ev.killer != ev.victim:
                data[ev.killer].points += 1
                ev.killer.chat(f"You have {data[ev.killer].points} points")
    """

    def __init__(self, name: str = ..., /, **fields: Union[int, float, str, bool]) -> None:
        """Declares the fields with their defaults, which also give their types.

        Args:
            name: positional only. 1 to 32 small letters, digits, _ and -. All plugins that use the
                name share the values. Without a name they belong to this plugin
            fields: 1 to 64 keywords like points=0. A default is a whole number, a number, a text of
                at most 255 bytes, or True or False
        Permission: storage
        Note: Plugins that share a name must give a field the same type.
        Note: Declare it while the plugin is loaded.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Note: A field that begins with True or False is read as True or False.
        Example:
            bank = PlayerData("bank", money=100, ratio=1.0, muted=False)
        """
        ...
    def __getitem__(self, player: Union["Player", int]) -> Any:
        """Gives the values of one player, which you read and write as fields.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            An object with the declared fields.
        Permission: storage
        Note: An unknown field raises ValueError.
        Example:
            data[player].points += 10
            data[player].title = "veteran"
        """
        ...
    def get(self, player: Union["Player", int], field: str) -> Union[int, float, str]:
        """Reads one field by its name.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            field: name of a declared field
        Returns:
            The value, or the default when the player has none.
        Permission: storage
        Example:
            points = data.get(player, "points")
        """
        ...
    def set(
        self,
        player: Union["Player", int],
        field: str,
        value: Union[int, float, str, bool],
    ) -> None:
        """Writes one field.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            field: name of a declared field
            value: a value of the type of the default
        Permission: storage
        Note: A value of another type raises ValueError.
        Example:
            data.set(player, "points", 100)
        """
        ...
    def add(
        self, player: Union["Player", int], field: str, amount: Union[int, float]
    ) -> Union[int, float]:
        """Adds to a number field.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            field: name of a number field
            amount: what to add, may be negative
        Returns:
            The new value.
        Permission: storage
        Note: A text field raises ValueError.
        Example:
            total = data.add(player, "points", -30)     # the new value
        """
        ...
    def saved(self, player: Union["Player", int]) -> bool:
        """Says whether the values will be there when the player comes again.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            False for bots, on a LAN server and for the player at the server's machine.
        Permission: storage
        Example:
            if not data.saved(player):
                player.chat("Your points end when you leave")
        """
        ...


class Skins:
    """Offers models for players and weapons in a menu. The server keeps what each player chose and
    bought.

    Permission: entities
    Note: Create it and add the skins while the plugin is loaded.
    Example:
        skins = Skins("/skins", title="Skins", currency=(data, "points"))
        skins.add("Arctic Avenger", model="arctic", team="t")
        skins.add("SAS", model="sas", team="ct", price=50)
        skins.add("VIP", model="vip", prize=True)
        skins.add("Guerilla", model="guerilla", team="t", price=20)
    """

    def __init__(
        self,
        command: str = "/skins",
        title: str = "Skins",
        currency: Optional[tuple[PlayerData, str]] = None,
    ) -> None:
        """Creates the list of skins and the command that opens its menu.

        Args:
            command: one word for the chat. Default "/skins"
            title: heading of the menu. Default "Skins"
            currency: (data, "field"): pay with a whole number field of PlayerData. Default None:
                game money
        Permission: entities
        Note: The command comes first here, the title second. Shop has them the other way round.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            looks = Skins("/looks", title="Looks")    # paid with the money of the game
        """
        ...
    def add(
        self,
        name: str,
        model: Optional[str] = None,
        weapon: Optional[str] = None,
        view: Optional[str] = None,
        hand: Optional[str] = None,
        world: Optional[str] = None,
        team: Optional[Union[str, int]] = None,
        access: Optional[str] = None,
        price: int = 0,
        prize: bool = False,
    ) -> None:
        """Adds one skin, for a player model or for a weapon.

        Args:
            name: name in the menu, 1 to 48 bytes, once per weapon or player
            model: folder in models/player, for a player skin
            weapon: weapon like "ak47", for a weapon skin
            view: model in the owner's hands
            hand: model as others see it
            world: model on the ground
            team: "t" or "ct". Default None: both
            access: admin flag letters needed. Default None: everybody
            price: 0 (default) is free. Else the player buys it once and keeps it
            prize: True: only `give` hands it out. Not together with a price
        Permission: entities
        Note: A player skin needs `model`. A weapon skin needs `weapon` and at least one of view,
            hand and world.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Note: A model file the server does not have is an error of the plugin in the log when the
            map starts. That skin is not added. --test-plugin runs without the files of the game and
            cannot tell.
        Example:
            looks.add(
                "Gold", weapon="ak47", view="models/v_ak47.mdl",
                hand="models/p_ak47.mdl", world="models/w_ak47.mdl", price=500,
            )
        """
        ...
    def show(self, player: Union["Player", int]) -> None:
        """Opens the skin menu for a player.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Permission: entities
        Note: It appears with the next frame.
        Example:
            skins.show(player)
        """
        ...
    def choose(
        self,
        player: Union["Player", int],
        name: Optional[str] = None,
        weapon: Optional[str] = None,
    ) -> None:
        """Sets what a player wears.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            name: name of the skin. Default None: the usual look
            weapon: weapon of the skin. Default None: the player model
        Permission: entities
        Note: Raises ValueError for an unknown skin or one the player does not own.
        Note: Team and access are not checked here. A skin of the other team is stored but not worn.
        Example:
            skins.choose(player, "SAS")
        """
        ...
    def chosen(
        self, player: Union["Player", int], weapon: Optional[str] = None
    ) -> Optional[str]:
        """Says what a player chose.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            weapon: weapon like "ak47". Default None: the player model
        Returns:
            The name, or None for the usual look.
        Permission: entities
        Note: The name is given even while the player may not wear it, for example in the other
            team.
        Example:
            wearing = skins.chosen(player)              # "SAS", or None for the usual look
        """
        ...
    def give(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """Makes a skin the player's own.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            name: name of the skin
            weapon: weapon of the skin. Default None: a player skin
        Returns:
            False when it was theirs before.
        Permission: entities
        Note: An unknown name raises ValueError.
        Example:
            new = skins.give(player, "SAS")             # False if it was theirs already
        """
        ...
    def take(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """Takes a skin away from a player.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            name: name of the skin
            weapon: weapon of the skin. Default None: a player skin
        Returns:
            False when they did not have it.
        Permission: entities
        Note: It works for a name the plugin does not offer any more.
        Example:
            had = skins.take(player, "SAS")
        """
        ...
    def owns(
        self, player: Union["Player", int], name: str, weapon: Optional[str] = None
    ) -> bool:
        """Says whether a player has a skin.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            name: name of the skin
            weapon: weapon of the skin. Default None: a player skin
        Returns:
            True or False. Always True for a skin that is free.
        Permission: entities
        Example:
            has_it = skins.owns(player, "SAS")          # True for every skin without a price
        """
        ...


class Zone:
    """Is a set of places on the map under one name, which knows who is in them.

    Permission: entities
    Note: Create the Zone while the plugin is loaded and add places while the map runs.
    Note: Places you add end with the map.
    Example:
        heal = Zone("heal")

        @mod.chat_command("/healhere")
        def heal_here(player, args):
            heal.add_round(player.origin, 128)
            return HookAction.SUPERCEDE

        @heal.on_inside(every=1.0)
        def healing(player):
            player.health = min(player.health + 5, 100)
    """

    def __init__(self, name: str) -> None:
        """Creates the zone. Boxes that the map has under this name join it by themselves.

        Args:
            name: 1 to 32 letters, digits, _ and -
        Permission: entities
        Note: Those boxes come from configs/places/<map>.toml. Their numbers are below 0 and
            `remove` cannot take them.
        Note: A wrong value raises ValueError in this line, also while the plugin is loaded.
        Example:
            finish = Zone("kz_end")      # also gets the boxes named kz_end in the file of the map
        """
        ...
    def on_enter(self, func: _F) -> _F:
        """Runs a function when a player comes into the zone.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Note: Fast players do not skip thin places.
        Example:
            @heal.on_enter
            def entered(player):
                player.chat("You are healed here")
        """
        ...
    def on_leave(self, func: _F) -> _F:
        """Runs a function when a player leaves the zone, also by death or leaving the server.

        Args:
            func: `func(player)`. Used as a decorator
        Returns:
            The function itself.
        Permission: entities
        Example:
            @heal.on_leave
            def left(player):
                player.chat("You left the place of healing")
        """
        ...
    def on_inside(self, every: float = 1.0) -> Callable[[_F], _F]:
        """Runs a function again and again for each player inside, the first time when they come.

        Args:
            every: seconds between two calls for one player, 0.1 to 3600. Default 1.0
        Returns:
            A decorator for `func(player)`.
        Permission: entities
        Example:
            @heal.on_inside(every=0.5)
            def show_edges(player):
                heal.show(player, seconds=0.5)
        """
        ...
    def add(self, corner: Sequence[float], other: Sequence[float]) -> int:
        """Adds a box that lasts until the map ends.

        Args:
            corner: (x, y, z) of one corner
            other: (x, y, z) of the opposite corner
        Returns:
            The number of the place.
        Permission: entities
        Note: A player is in a box when any part of them is.
        Note: A plugin has at most 512 places.
        Example:
            box = heal.add((x - 64, y - 64, z - 40), (x + 64, y + 64, z + 60))
        """
        ...
    def add_round(
        self, center: Sequence[float], radius: float, height: Optional[float] = None
    ) -> int:
        """Adds a round place.

        Args:
            center: (x, y, z) of the middle
            radius: 0 to 65536 units
            height: how far it reaches down and up from the middle, above 0. Default None: no end
        Returns:
            The number of the place.
        Permission: entities
        Note: A player is in a round place when their middle is.
        Example:
            ring = heal.add_round((x, y, z), 600, height=200)
        """
        ...
    def resize(
        self,
        place: int,
        radius: float,
        seconds: float = 0.0,
        center: Optional[Sequence[float]] = None,
    ) -> bool:
        """Lets a round place grow, shrink or wander over a time.

        Args:
            place: number that `add_round` gave
            radius: new radius, 0 to 65536
            seconds: time for the change, 0 to 86400. Default 0: at once
            center: new middle. Default None: stays
        Returns:
            False when the place is gone or is a box.
        Permission: entities
        Example:
            heal.resize(ring, 100, seconds=2)        # it closes in within 2 seconds
        """
        ...
    def remove(self, place: int) -> bool:
        """Removes one place.

        Args:
            place: number that `add` or `add_round` gave
        Returns:
            False when the zone has no such place that you added.
        Permission: entities
        Example:
            heal.remove(box)
        """
        ...
    def has(self, player: Union["Player", int]) -> bool:
        """Says whether a living player is in the zone now.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
        Returns:
            True or False.
        Permission: entities
        Example:
            if heal.has(player):
                player.center_print("You are in the zone")
        """
        ...
    def players(self) -> list["Player"]:
        """Lists the living players in the zone.

        Returns:
            A list of Player.
        Permission: entities
        Example:
            for player in heal.players():
                player.center_print("Healing")
        """
        ...
    def places(self) -> list[Any]:
        """Lists the places of the zone.

        Returns:
            A list: for a box [number, corner, corner], for a round place [number, middle, radius
            now].
        Permission: entities
        Example:
            for place in heal.places():
                mod.log(f"place {place}")
        """
        ...
    def time(self) -> float:
        """Gives the time of the crossing inside `on_enter` and `on_leave`, elsewhere the time now.

        Returns:
            Seconds of the server clock, finer than one frame.
        Permission: entities
        Note: Use it to time runs.
        Example:
            now = heal.time()
        """
        ...
    def show(
        self,
        player: Union["Player", int],
        seconds: float = 1.0,
        color: Sequence[int] = (0, 255, 0),
    ) -> None:
        """Draws the edges of the places near a player, for that player only.

        Args:
            player: the player: a Player, or its entity number (slot + 1)
            seconds: 0.1 to 25. Default 1.0
            color: (red, green, blue). Default (0, 255, 0)
        Permission: entities
        Note: Only edges within 1500 units are drawn.
        Example:
            heal.show(player, seconds=3, color=(255, 0, 0))
        """
        ...


class Hud:
    """Is a named text on the screen that does not overwrite those of other plugins.

    Permission: messages
    Note: A client shows four texts at once. When more want to, the higher priority wins and the
        others wait.
    Example:
        score = Hud("score", x=0.02, y=0.25, color=(255, 200, 0), priority=1)

        @mod.chat_command("/me")
        def me(player, args):
            score.show(player, f"{player.name}: {player.health:.0f} health", seconds=5)
            return HookAction.SUPERCEDE
    AMXX: next_hudchannel, CreateHudSyncObj, ShowSyncHudMsg, ClearSyncHud
    """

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
    ) -> None:
        """Sets the name and look of the text.

        Args:
            name: 1 to 64 bytes. A new text of the same name replaces the old one
            x: 0 left to 1 right. -1 (default) is the middle
            y: 0 top to 1 bottom. -1 (default) is the middle
            color: (red, green, blue), 0 to 255. Default white
            priority: whole number. Higher wins a place on the screen. Default 0
            effect: None (default), "flicker" or "type" (letter by letter)
            fade_in: seconds, 0 to 60. With "type" it is the time for each letter
            fade_out: seconds, 0 to 60
        Note: Nothing is sent here. A wrong value raises ValueError at `show`.
        Example:
            news = Hud(
                "news", x=-1.0, y=0.2, color=(0, 255, 0), priority=5,
                effect="type", fade_in=0.05, fade_out=0.5,
            )
        AMXX: CreateHudSyncObj
        """
        ...
    def show(
        self,
        player: Union["Player", int, None],
        text: str,
        seconds: Optional[float] = None,
    ) -> bool:
        """Shows the text to a player or to all.

        Args:
            player: a Player, its entity number, or None for all players
            text: at most 511 bytes
            seconds: how long, above 0. Default None: until cleared or the map ends
        Returns:
            True when at least one player has it on screen now. False while it waits for a place,
            and for bots.
        Permission: messages
        Note: A player has at most 32 texts.
        Example:
            news.show(None, "The round is on", seconds=4)     # None is all players
        AMXX: ShowSyncHudMsg
        """
        ...
    def clear(self, player: Union["Player", int, None] = None) -> None:
        """Takes the text away.

        Args:
            player: a Player, its entity number, or None (default) for all
        Permission: messages
        Example:
            news.clear(player)
        AMXX: ClearSyncHud
        """
        ...


class Entity:
    """Holds one entity of the map, with every field of `entvars_t` as an attribute.

    Permission: entities
    Note: When it is gone, `valid` is False, reads of `classname` and `health` give `''` and 0.0,
        and writes raise `ValueError`.
    Note: `index`, `valid`, `classname`, `health`, `flags`, `origin`, `velocity` and `bounds` can be
        read without the permission.
    Example:
        crate = mod.create_entity("info_target")
        crate.origin = player.origin
        crate.health = 50
    """

    index: int
    """Holds the number of the entity in the server's table; 0 is the world, 1 to 32 are players."""
    valid: bool
    """Holds whether the entity still exists, also False when its number belongs to a new entity.

    Example:
        if ent.valid:
            ent.health = 10
    AMXX: is_valid_ent, pev_valid
    """
    classname: str
    """Holds the class name, such as `player` or `hostage_entity`. Can be set.

    AMXX: pev_classname
    """
    targetname: str
    """Holds the name that buttons and triggers of the map use for it. Can be set.

    AMXX: pev_targetname
    """
    netname: str
    """Holds the net name; for a player this is the player's name. Can be set.

    AMXX: pev_netname
    """
    health: float
    """Holds the health points. Can be set.

    AMXX: pev_health
    """
    flags: int
    """Holds the `FL_` bits of the entity. Can be set.

    Note: The server does not let a plugin set every bit.
    AMXX: pev_flags
    """
    origin: Vec3
    """Holds the position in map units. Can be set.

    AMXX: pev_origin, entity_set_origin
    """
    velocity: Vec3
    """Holds the speed in map units per second for each axis. Can be set.

    AMXX: pev_velocity
    """
    angles: Vec3
    """Holds pitch, yaw and roll in degrees. Can be set.

    AMXX: pev_angles
    """
    model: str
    """Holds the model name. Can be set; an empty string takes the model away.

    Note: The model has to be precached.
    Example:
        ent.model = "models/w_ak47.mdl"
    AMXX: pev_model, entity_set_model
    """
    viewmodel: str
    """Holds the model a player sees in the hands. Can be set.

    Note: The model has to be precached.
    AMXX: pev_viewmodel2
    """
    weaponmodel: str
    """Holds the model that others see in a player's hands. Can be set.

    Note: The model has to be precached.
    AMXX: pev_weaponmodel2
    """
    skin: int
    """Holds the skin number of the model. Can be set.

    AMXX: pev_skin
    """
    body: int
    """Holds the body number of the model. Can be set.

    AMXX: pev_body
    """
    sequence: int
    """Holds the number of the animation the model plays. Can be set.

    AMXX: pev_sequence
    """
    frame: float
    """Holds where in the animation the model is, 0 to 255. Can be set.

    AMXX: pev_frame
    """
    framerate: float
    """Holds the speed of the animation, 1.0 is normal. Can be set.

    AMXX: pev_framerate
    """
    solid: int
    """Holds how others touch it: 0 not, 1 trigger, 2 box, 3 box for monsters, 4 brush. Can be set.

    Note: 4 is accepted only with a brush model such as `*1`, other numbers raise `ValueError`.
    AMXX: pev_solid
    """
    movetype: int
    """Holds how it moves, a `MOVETYPE_` number from 0 to 13. Can be set.

    AMXX: pev_movetype
    """
    nextthink: float
    """Holds the time of `mod.time` in seconds at which the entity thinks next. Can be set.

    Example:
        ent.nextthink = mod.time + 1.0
    AMXX: pev_nextthink
    """
    owner: Optional["Entity"]
    """Holds the entity it belongs to, or `None`. Can be set, also to a `Player`.

    Example:
        ent.owner = player
    AMXX: pev_owner
    """
    deadflag: int
    """Holds the death state, 0 for alive. Can be set.

    AMXX: pev_deadflag
    """
    mins: Vec3
    """Holds the lower corner of the box, relative to `origin`. Can be set.

    Note: `set_size` sets both corners and checks them.
    AMXX: pev_mins
    """
    maxs: Vec3
    """Holds the upper corner of the box, relative to `origin`. Can be set.

    Note: `set_size` sets both corners and checks them.
    AMXX: pev_maxs
    """
    absmin: Vec3
    """Holds the lower corner of the box in the map.

    AMXX: pev_absmin
    """
    absmax: Vec3
    """Holds the upper corner of the box in the map.

    AMXX: pev_absmax
    """
    bounds: Optional[tuple[Vec3, Vec3]]
    """Holds the box in the map as `(mins, maxs)`, or `None`. Read only."""
    iuser1: int
    """Holds a whole number that the game leaves to plugins; also `iuser2` to `iuser4`. Can be set.

    Example:
        ent.iuser1 = 3
    AMXX: pev_iuser1
    """
    fuser1: float
    """Holds a decimal number that the game leaves to plugins; also `fuser2` to `fuser4`. Can be set.

    AMXX: pev_fuser1
    """
    vuser1: Vec3
    """Holds three numbers that the game leaves to plugins; also `vuser2` to `vuser4`. Can be set.

    AMXX: pev_vuser1
    """
    euser1: Optional["Entity"]
    """Holds an entity that the plugin chooses, or `None`. Can be set.

    AMXX: pev_euser1
    """

    def __getattr__(self, name: str) -> Any:
        """Gives any other field of `entvars_t` by its name in small letters, such as `takedamage`,
        `renderfx`, `max_health` or `view_ofs`.

        Args:
            name: field name
        Returns:
            The value. An unknown name raises `AttributeError`.
        Permission: entities
        Example:
            if ent.takedamage == 0:
                ent.takedamage = 2
        AMXX: pev, entity_get_int
        """
        ...
    def __setattr__(self, name: str, value: Any) -> None:
        """Sets a field of the entity by its name.

        Args:
            name: field name
            value: of the same kind as the field has
        Returns:
            Nothing. `AttributeError` for a name that cannot be set, `ValueError` for a wrong value
            or a gone entity.
        Permission: entities
        Example:
            ent.renderfx = RenderFx.GLOW_SHELL
            ent.rendercolor = (0, 255, 0)
            ent.renderamt = 16
        AMXX: set_pev, entity_set_int
        """
        ...

    def set_size(self, mins: Vec3, maxs: Vec3) -> None:
        """Sets the box of the entity.

        Args:
            mins: lower corner relative to `origin`
            maxs: upper corner, not below `mins`
        Permission: entities
        Note: `ValueError` when `mins` is above `maxs`.
        Example:
            ent.set_size((-16, -16, 0), (16, 16, 32))
        AMXX: entity_set_size
        """
        ...
    def key_value(self, key: str, value: str) -> None:
        """Gives the entity a key and value as a map does.

        Args:
            key: key name
            value: text
        Permission: entities
        Note: Call it before `spawn`.
        Example:
            gun = mod.create_entity("armoury_entity")
            gun.key_value("item", "3")
            gun.spawn()
        AMXX: DispatchKeyValue
        """
        ...
    def spawn(self) -> bool:
        """Lets the game start the entity.

        Returns:
            False if the entity did not want to live.
        Permission: entities
        Note: Players are spawned with `player.respawn`, not with this.
        Example:
            h = mod.create_entity("hostage_entity")
            h.origin = player.origin
            h.spawn()
        AMXX: DispatchSpawn
        """
        ...
    def remove(self) -> None:
        """Removes the entity.

        Permission: entities
        Note: The world and players cannot be removed (`ValueError`).
        Example:
            mod.create_entity("info_target").remove()
        AMXX: remove_entity
        """
        ...
    def tie(self) -> None:
        """Makes the entity go away when the plugin is unloaded, loaded anew or stopped by an error.

        Permission: entities
        Example:
            ent.tie()
        """
    def goes_back(self) -> None:
        """Makes the entity go back in time with the game on a `Rewind`.

        Permission: entities
        Example:
            ent.goes_back()
        """
        ...
    def maker(self) -> Optional[str]:
        """Gives the plugin that made the entity.

        Returns:
            The plugin id, or `None` for an entity of the map or the game.
        Permission: entities
        Example:
            mod.log(ent.maker())
        """
        ...

    def damage(
        self,
        amount: "builtins.float",
        attacker: Optional[Union["Entity", "Player", int]] = None,
        inflictor: Optional[Union["Entity", "Player", int]] = None,
        bits: int = 0,
    ) -> bool:
        """Hurts a player, a hostage or a breakable.

        Args:
            amount: damage points, 0 or more
            attacker: who did it, or `None`
            inflictor: the thing that hit; without it the attacker
            bits: `DMG_` bits, default 0
        Returns:
            True if it was hurt.
        Permission: entities
        Note: The game may scale the amount: a hostage loses 1.75 times as much.
        Note: The hooks of the same plugin that this sets off are not run during the call (pre) or
            come later (post).
        Example:
            target.entity.damage(10, attacker=player)
        AMXX: ExecuteHam(Ham_TakeDamage)
        """
        ...
    def use(
        self,
        by: Optional[Union["Entity", "Player", int]] = None,
        how: int = 3,
        value: "builtins.float" = 0.0,
    ) -> None:
        """Does what a player does who uses the entity.

        Args:
            by: the user, or `None`
            how: 0 off, 1 on, 2 set, 3 toggle (default)
            value: number for `how=2`
        Permission: entities
        Note: Not for players or the world (`ValueError`).
        Note: The hooks of the same plugin that this sets off are not run during the call (pre) or
            come later (post).
        Example:
            ent.use(player)
        AMXX: ExecuteHam(Ham_Use)
        """
        ...
    def touch(self, other: Union["Entity", "Player", int]) -> None:
        """Does what the game does when `other` runs into the entity.

        Args:
            other: the entity or player that touches
        Permission: entities
        Note: Not for players or the world (`ValueError`).
        Note: The hooks of the same plugin that this sets off are not run during the call (pre) or
            come later (post).
        Example:
            ent.touch(player)
        AMXX: DLLFunc_Touch, fake_touch
        """
        ...
    def think(self) -> None:
        """Does what the entity does at its `nextthink`.

        Permission: entities
        Note: Not for players or the world (`ValueError`).
        Note: The hooks of the same plugin that this sets off are not run during the call (pre) or
            come later (post).
        Example:
            ent.think()
        AMXX: DLLFunc_Think, call_think
        """
        ...
    def drop_to_floor(self) -> bool:
        """Puts the entity on the floor below it.

        Returns:
            True if there was a floor within 256 units.
        Permission: entities
        Example:
            ent.drop_to_floor()
        AMXX: drop_to_floor
        """
        ...
    def walk(self, yaw: "builtins.float", distance: "builtins.float") -> bool:
        """Moves the entity one step on the ground, stairs too.

        Args:
            yaw: direction in degrees
            distance: length in map units
        Returns:
            True if there was room.
        Permission: entities
        Note: Not for players or the world (`ValueError`).
        Example:
            ent.walk(90.0, 8.0)
        AMXX: engfunc(EngFunc_WalkMove)
        """
        ...
    def play(self, sequence: Union[str, int], speed: "builtins.float" = 1.0) -> None:
        """Plays an animation of the model from its first frame.

        Args:
            sequence: name or number
            speed: 1.0 is normal
        Returns:
            Nothing. `ValueError` when the entity has no model with sequences. Also `ValueError` for
            an unknown sequence.
        Permission: entities
        Example:
            ent.play("idle1", speed=1.0)
        """
        ...
    def find_sequence(
        self, name: str
    ) -> Optional[tuple[int, "builtins.float", int, "builtins.float"]]:
        """Looks an animation of the model up by name.

        Args:
            name: sequence name
        Returns:
            `(number, frames per second out of 256, 1 if it loops, walking speed)`, or `None` if the
            model has no such name. `ValueError` when the entity has no model with sequences.
        Permission: entities
        Example:
            found = ent.find_sequence("walk")
        AMXX: lookup_sequence
        """
        ...
    def set_controller(
        self, controller: int, value: "builtins.float"
    ) -> Optional["builtins.float"]:
        """Turns a part of the model.

        Args:
            controller: 0 to 3
            value: usually degrees
        Returns:
            Where the part is now, or `None` if the model has no such controller. `ValueError` when
            the entity has no model with sequences.
        Permission: entities
        Example:
            ent.set_controller(0, 45.0)
        AMXX: set_controller
        """
        ...
    def model_box(self, sequence: Optional[int] = None) -> Optional[tuple[Vec3, Vec3]]:
        """Gives the box around one animation or the whole model.

        Args:
            sequence: sequence number; `None` for the whole model
        Returns:
            `(mins, maxs)` or `None`. `ValueError` when the entity has no model with sequences.
        Permission: entities
        Example:
            box = ent.model_box()
        """
        ...

    def can_see(self, other: Union["Entity", "Player", int]) -> bool:
        """Checks that no wall is between its eyes and the other.

        Args:
            other: entity or player
        Returns:
            True if its eyes reach the eyes or the middle of the other.
        Permission: entities
        Note: Where it looks does not matter.
        Example:
            if ent.can_see(player):
                mod.log("seen")
        AMXX: is_visible
        """
        ...
    def in_view_cone(self, point: Vec3, height: bool = False) -> bool:
        """Checks whether a point is inside the view angle of the entity.

        Args:
            point: position in map units
            height: True also takes up and down into account
        Returns:
            True if the point is in the cone; walls do not count.
        Permission: entities
        Note: The width is the field `fov`. It is 0 for entities that are not players, so set it
            first.
        Note: Without `height` the body angles count, with it the view angles `v_angle`.
        Example:
            ent.fov = 90
            if ent.in_view_cone(player.origin):
                mod.log("in front")
        AMXX: is_in_viewcone
        """
        ...

    def explode_time(self) -> "builtins.float":
        """Gives when the planted bomb goes off.

        Returns:
            Server time in seconds, to compare with `mod.time`.
        Note: Only for the planted bomb, else `ValueError`.
        Example:
            left = bomb.explode_time() - mod.time
        AMXX: cs_get_c4_explode_time
        """
        ...
    def set_explode_time(self, time: "builtins.float") -> None:
        """Sets when the planted bomb goes off.

        Args:
            time: server time in seconds
        Permission: entities
        Note: Only for the planted bomb, else `ValueError`.
        Example:
            bomb.set_explode_time(mod.time + 60)
        AMXX: cs_set_c4_explode_time
        """
        ...
    def defuser(self) -> Optional["Player"]:
        """Gives who is defusing the planted bomb.

        Returns:
            A `Player`, or `None`.
        Note: Only for the planted bomb, else `ValueError`.
        Example:
            who = bomb.defuser()
        """
        ...
    def set_defusing(self, on: bool) -> None:
        """Sets whether the bomb counts as being defused.

        Args:
            on: False throws away the time the defuser has spent
        Permission: entities
        Note: Only for the planted bomb, else `ValueError`.
        Example:
            bomb.set_defusing(False)
        AMXX: cs_set_c4_defusing
        """
        ...
    def hostage(self) -> HostageInfo:
        """Gives the state of a hostage.

        Returns:
            A `HostageInfo` with `number`, `leader`, `last_use` and `next_use`.
        Note: Only for a `hostage_entity` or `monster_scientist`, else `ValueError`.
        Example:
            info = hostage.hostage()
            if info.leader:
                mod.log(info.number)
        """
        ...
    def set_hostage_leader(self, leader: Optional[Union["Player", "Entity"]]) -> None:
        """Makes the hostage follow somebody.

        Args:
            leader: a player or entity; `None` for nobody
        Permission: entities
        Note: Only for a `hostage_entity` or `monster_scientist`, else `ValueError`.
        Example:
            hostage.set_hostage_leader(player)
        AMXX: cs_set_hostage_foll
        """
        ...
    def set_hostage_last_use(self, time: "builtins.float") -> None:
        """Sets when the hostage was used last.

        Args:
            time: server time in seconds
        Permission: entities
        Note: Only for a `hostage_entity` or `monster_scientist`, else `ValueError`.
        Example:
            hostage.set_hostage_last_use(mod.time)
        AMXX: cs_set_hostage_lastuse
        """
        ...
    def set_hostage_next_use(self, time: "builtins.float") -> None:
        """Sets from when the hostage can be used again.

        Args:
            time: server time in seconds
        Permission: entities
        Note: Only for a `hostage_entity` or `monster_scientist`, else `ValueError`.
        Example:
            hostage.set_hostage_next_use(mod.time + 2)
        AMXX: cs_set_hostage_nextuse
        """
        ...
    def armoury(self) -> ArmouryInfo:
        """Gives what a weapon lying in the map hands out.

        Returns:
            An `ArmouryInfo` with `item` (a `WeaponId`) and `count`.
        Note: Only for an `armoury_entity`, else `ValueError`.
        Example:
            info = spot.armoury()
            mod.log(info.item, info.count)
        AMXX: cs_get_armoury_type
        """
        ...
    def set_armoury(self, item: "builtins.int", count: Optional["builtins.int"] = None) -> None:
        """Changes what a weapon lying in the map hands out.

        Args:
            item: HE, flashbang or smoke grenade, Scout, XM1014, MAC10, AUG, MP5, TMP, P90, SG552,
                AK47, M4A1, AWP, G3SG1, M3, M249, or 31 (vest) and 32 (vest and helmet)
            count: how many, 0 hides it; `None` keeps the number
        Permission: entities
        Note: Only for an `armoury_entity`, else `ValueError`.
        Note: Other numbers raise `ValueError`.
        Example:
            spot.set_armoury(WeaponId.AWP, 2)
        AMXX: cs_set_armoury_type
        """
        ...
    def box_weapon(self) -> Optional[BoxWeapon]:
        """Gives the weapon in a box that lies on the ground.

        Returns:
            A `BoxWeapon` with `id` and `clip`, or `None` when only ammo is in the box.
        Note: Only for a `weaponbox`, else `ValueError`.
        Example:
            for box in mod.entities("weaponbox"):
                gun = box.box_weapon()
                if gun:
                    mod.log(gun.id, gun.clip)
        AMXX: cs_get_weaponbox_item
        """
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
    """A player on the server, by slot. Reads the player's state, changes it, and sends messages,
    sounds and menus to them.

    Note: After the player leaves, most fields read 0, "", or False, and some (such as userid and
        gravity) raise ValueError.
    Note: Fields can be read without a permission unless their entry says otherwise. Changing the
        game needs the permission "entities".
    Note: Every argument can be given by position or by its name. A wrong name raises TypeError.
    Example:
        for player in mod.players():
            player.chat("Hello, " + player.name)
    """

    slot: int
    """The player's slot, 0 to 31."""
    index: int
    """The player's entity number, the slot plus 1."""
    ent_index: int
    """The same number as index, the slot plus 1."""
    active: bool
    """True while the player is on the server and in the game.

    AMXX: is_user_connected
    """
    name: str
    """The player's name.

    Example:
        player.chat("You are " + player.name)
    AMXX: get_user_name
    """
    steamid: str
    """The id the server gives the player, a text.

    Note: A bot has "BOT". Do not use it as a key for bots or LAN players, they have no id of their
        own.
    Example:
        mod.log(player.steamid)
    AMXX: get_user_authid
    """
    ip: str
    """The player's network address as "address:port".

    Note: The port is part of the text.
    Example:
        address = player.ip.split(":")[0]
    AMXX: get_user_ip
    """
    ping: int
    """The player's ping in milliseconds.

    Note: Bots have 0.
    AMXX: get_user_ping
    """
    loss: int
    """The share of the player's packets that get lost, in percent.

    AMXX: get_user_ping
    """
    health: float
    """The player's health. Can be set.

    Permission: entities
    Note: 0 or less kills a living player, which counts as a suicide.
    Note: max_health does not limit it.
    Note: Only setting it needs the permission.
    Example:
        player.health = 75
        player.health += 10
    AMXX: get_user_health, set_user_health
    """
    max_health: float
    """The highest health the game gives back to this player, 100 usually. Can be set.

    Permission: entities
    Note: It does not change health, and health can be set above it.
    Note: Values of 0 or less are ignored.
    Note: Only setting it needs the permission.
    Example:
        player.max_health = 150
    """
    armor: int
    """The player's armor points. Can be set.

    Permission: entities
    Note: Setting a value above 0 always gives vest and helmet, 0 removes the armor. Use set_armor
        to choose the kind.
    Note: The largest value is 999.
    Note: Only setting it needs the permission.
    Example:
        player.armor = 100
    AMXX: get_user_armor, set_user_armor
    """
    armor_kind: int
    """What protects the player: Armor.NONE (0), Armor.KEVLAR (1, vest) or Armor.VESTHELM (2, vest and
    helmet).

    Example:
        if player.armor_kind != Armor.VESTHELM:
            player.set_armor(100)
    AMXX: cs_get_user_armor
    """
    money: int
    """The player's money, 0 to 16000. Can be set.

    Permission: entities
    Note: A value outside the range is brought into it. The money on the screen flashes.
    Note: Only setting it needs the permission.
    Example:
        player.money = 5000
    AMXX: cs_get_user_money, cs_set_user_money
    """
    frags: int
    """The player's kills on the scoreboard. A suicide takes one away. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.frags = 10
    AMXX: get_user_frags, set_user_frags
    """
    deaths: int
    """The player's deaths on the scoreboard. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.deaths = 3
    AMXX: get_user_deaths, cs_set_user_deaths
    """
    score: Tuple[int, int]
    """Frags and deaths together, as (frags, deaths). Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.score = (7, 2)
        frags, deaths = player.score
    """
    team: int
    """The player's team: 0 none, Team.T (1), Team.CT (2) or Team.SPECTATOR (3). Can be set.

    Permission: entities
    Note: Setting it is the same as set_team: no respawn, and a living player dies only on the way
        to the spectators.
    Note: Only setting it needs the permission.
    Note: Takes "t", "ct" and "spec" as well as the numbers of Team. Anything else raises
        ValueError.
    Example:
        if player.team == Team.CT:
            player.chat("You guard the bomb sites")
    AMXX: get_user_team, cs_set_user_team
    """
    alive: bool
    """True while the player is alive.

    Note: After slay or respawn it may show the old value until a later frame.
    Example:
        if player.alive:
            player.health = 200
    AMXX: is_user_alive
    """
    is_alive: bool
    """The same as alive.

    AMXX: is_user_alive
    """
    is_bot: bool
    """True for a bot.

    Example:
        humans = [p for p in mod.players() if not p.is_bot]
    AMXX: is_user_bot
    """
    active_weapon: int
    """The number of the weapon in the player's hands (a WeaponId), 0 if none.

    Note: After giving or removing a weapon it may show the old value until a later frame.
    Example:
        player.give_item("weapon_ak47")
    AMXX: get_user_weapon
    """
    clip: int
    """The rounds in the magazine of the weapon in the player's hands.

    Note: -1 when there is no weapon.
    Example:
        if player.clip == 0:
            player.center_print("Reload!")
    AMXX: get_user_weapon
    """
    bpammo: int
    """The reserve ammo for the weapon in the player's hands.

    Example:
        player.center_print("Reserve: " + str(player.bpammo))
    AMXX: get_user_ammo
    """
    has_defuser: bool
    """True if the player carries a defuse kit. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.has_defuser = True
    AMXX: cs_get_user_defuse, cs_set_user_defuse
    """
    has_nvg: bool
    """True if the player owns night vision goggles. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.has_nvg = True
    AMXX: cs_get_user_nvg, cs_set_user_nvg
    """
    admin_flags: int
    """The player's admin flags as bits: a is 1, b is 2, c is 4 and so on to z.

    Note: Read it here, change it with set_flags, add_flags and remove_flags. has_flag is easier to
        use.
    Example:
        player.set_flags("abc")
    AMXX: get_user_flags
    """
    lang: str
    """The player's language code, such as "en" or "de". Can be set.

    Note: Setting it needs no permission. A code the server does not know raises ValueError.
    Note: set_lang tells whether the code was taken.
    Example:
        player.lang = "de"
    """
    origin: Vec3
    """The player's position on the map, (x, y, z). Can be set.

    Permission: entities
    Note: Nothing checks whether the new place is free, the player can get stuck.
    Note: Only setting it needs the permission.
    Example:
        x, y, z = player.origin
        player.origin = (x, y, z + 64)
    AMXX: get_user_origin, set_user_origin
    """
    velocity: Vec3
    """The player's speed and direction, (x, y, z) in units per second. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        x, y, z = player.velocity
        player.velocity = (x, y, 400)
    """
    aim_origin: Vec3
    """The point the player's view line hits, up to 8192 units away.

    Example:
        spot = player.aim_origin
        mod.log(str(spot))
    AMXX: get_user_origin
    """
    flags: int
    """The player's entity flags as bits, the FL_ values of the original game (512 is on the ground).

    Example:
        standing = player.flags & 512 != 0
    AMXX: get_entity_flags
    """
    on_ground: bool
    """True while the player stands on something.

    Example:
        if player.on_ground:
            player.velocity = (0, 0, 300)
    """
    buttons: int
    """The buttons (Button bits) of the player's command that ran last. In a hook about a command, the
    buttons of that command.

    Example:
        if player.buttons & Button.USE:
            player.center_print("Using")
    AMXX: get_user_button
    """
    old_buttons: int
    """The buttons of the command before. In the think hooks, a bit set in buttons but not here was
    just pressed.

    Example:
        just_pressed = player.buttons & ~player.old_buttons
    AMXX: get_user_oldbutton
    """
    gravity: float
    """The player's pull of gravity, 1.0 is normal and 0.5 is half. Can be set.

    Permission: entities
    Note: 0 also means normal and reads as 1.0. A negative value is ignored.
    Note: A respawn brings it back to 1.0.
    Note: Only setting it needs the permission.
    Example:
        player.gravity = 0.5
    AMXX: get_user_gravity, set_user_gravity
    """
    maxspeed: float
    """The highest running speed in units per second, 250 with a knife. Can be set.

    Permission: entities
    Note: The value stays over weapon changes, respawns and new rounds. Set 0 to give the speed of
        the weapon back.
    Note: Only setting it needs the permission.
    Example:
        player.maxspeed = 320
    AMXX: get_user_maxspeed, set_user_maxspeed
    """
    godmode: bool
    """True while the player takes no damage. Can be set.

    Permission: entities
    Note: A respawn ends it.
    Note: Only setting it needs the permission.
    Example:
        player.godmode = True
        player.damage(50)
    AMXX: get_user_godmode, set_user_godmode
    """
    noclip: bool
    """True while the player flies through walls. Can be set.

    Permission: entities
    Note: A respawn ends it.
    Note: Only setting it needs the permission.
    Example:
        player.noclip = True
    AMXX: get_user_noclip, set_user_noclip
    """
    footsteps: bool
    """True if others hear the player's steps. Can be set.

    Permission: entities
    Note: True means steps are heard. This is the opposite of set_footsteps(silent).
    Note: Only setting it needs the permission.
    Example:
        player.footsteps = False
    AMXX: get_user_footsteps, set_user_footsteps
    """
    model: Optional[str]
    """The name of the player model the player wears, such as "urban". Can be set.

    Permission: entities
    Note: None gives the model of the team back.
    Note: A set model stays over respawns and rounds.
    Note: A model of your own must be a file the players can get, precache it while the plugin
        loads.
    Note: Only setting it needs the permission.
    Note: A model the server does not have raises ValueError.
    Example:
        player.model = "vip"
        player.model = None
    AMXX: cs_get_user_model, cs_set_user_model, cs_reset_user_model
    """
    submodel: "builtins.int"
    """The body number of the player model, 0 to 255. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.submodel = 1
    AMXX: cs_get_user_submodel, cs_set_user_submodel
    """
    rendering: Tuple["builtins.int", Rgb, "builtins.int", "builtins.int"]
    """How the player is drawn, as (fx, (red, green, blue), mode, amount).

    Note: All values are whole numbers. Change it with set_rendering.
    Example:
        player.set_rendering(RenderFx.GLOW_SHELL, (255, 0, 0), RenderMode.NORMAL, 16)
        fx, color, mode, amount = player.rendering
    AMXX: get_user_rendering
    """
    userid: "builtins.int"
    """The number of this connection, new each time somebody joins.

    Note: Raises ValueError when the player has left.
    Example:
        key = player.userid
    AMXX: get_user_userid
    """
    authorized: bool
    """True once the server has accepted the player's id.

    Example:
        if player.authorized:
            mod.log(player.steamid)
    AMXX: is_user_authorized
    """
    connecting: bool
    """True while the player is still joining.

    AMXX: is_user_connecting
    """
    time_connected: "builtins.float"
    """How long ago the connection started, in seconds.

    Example:
        minutes = player.time_connected / 60
    AMXX: get_user_time
    """
    time_in_game: "builtins.float"
    """How long ago the player entered the game, in seconds.

    Example:
        seconds = player.time_in_game
    AMXX: get_user_time
    """
    is_hltv: bool
    """True for an HLTV proxy.

    AMXX: is_user_hltv
    """
    in_buyzone: bool
    """True while the player stands in a buy zone.

    Example:
        if player.in_buyzone:
            player.chat("You can buy here")
    AMXX: cs_get_user_buyzone
    """
    zones: "builtins.int"
    """The map zones the player stands in, a sum of 1 buy, 2 bomb site, 4 hostage rescue, 8 escape and
    16 VIP safety.

    Example:
        at_bomb_site = player.zones & 2 != 0
    AMXX: cs_get_user_mapzones
    """
    can_plant: bool
    """True if the player carries the bomb and stands on a bomb site.

    Example:
        if player.can_plant:
            player.center_print("Plant here")
    AMXX: cs_get_user_plant
    """
    fov: "builtins.int"
    """The player's field of view in degrees, 90 without zoom.

    Example:
        zoomed = player.fov < 90
    """
    zoom: "builtins.int"
    """The player's zoom: 0 none, 2 first step, 3 second step, 4 the scope of the AUG and SG552. Can be
    set.

    Permission: entities
    Note: 1 also means no zoom. Other numbers raise ValueError.
    Note: set_zoom can hold the zoom over shots and reloads.
    Note: Only setting it needs the permission.
    Example:
        player.zoom = 2
    AMXX: cs_get_user_zoom, cs_set_user_zoom
    """
    has_primary: bool
    """True if the player carries a primary weapon (rifle, shotgun, machine gun or submachine gun).

    Example:
        if not player.has_primary:
            player.give_item("weapon_mp5navy")
    AMXX: cs_get_user_hasprim
    """
    has_shield: bool
    """True if the player carries the tactical shield.

    Example:
        player.give_item("weapon_shield")
    AMXX: cs_get_user_shield
    """
    has_bomb: bool
    """Whether the player carries the bomb. Can be set.

    Permission: entities
    Note: Setting True gives the C4 with its icon, False takes it away. A dead player cannot get it.
    Note: Only setting it needs the permission.
    Example:
        player.has_bomb = True
        player.has_bomb = False
    AMXX: cs_set_user_plant
    """
    vip: bool
    """True if the player is the VIP. Can be set.

    Permission: entities
    Note: Setting True also gives the VIP model.
    Note: Only setting it needs the permission.
    Example:
        player.vip = True
    AMXX: cs_get_user_vip, cs_set_user_vip
    """
    team_killer: bool
    """The mark that the player has just killed a teammate. Can be set.

    Permission: entities
    Note: Setting the field changes only the mark and takes no frags. set_team_killer can take them.
    Note: Only setting it needs the permission.
    Example:
        player.team_killer = True
    AMXX: cs_get_user_tked, cs_set_user_tked
    """
    hostage_kills: "builtins.int"
    """How many hostages the player has killed. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        player.hostage_kills = 0
    AMXX: cs_get_user_hostagekills, cs_set_user_hostagekills
    """
    last_activity: "builtins.float"
    """The server time, in seconds, when the player last moved. Can be set.

    Permission: entities
    Note: Only setting it needs the permission.
    Example:
        idle_since = player.last_activity
    AMXX: cs_get_user_lastactivity, cs_set_user_lastactivity
    """
    last_attacker: Tuple[Optional["Player"], "builtins.int", "builtins.int"]
    """Who hurt the player last, as (attacker, weapon number, hit group). The attacker is None if no
    player did it.

    Example:
        attacker, weapon, hitgroup = other.last_attacker
    AMXX: get_user_attacker
    """

    def __init__(self, slot: int) -> None:
        """Makes a handle for the player of a slot.

        Args:
            slot: the slot, 0 to 31
        Returns:
            A Player.
        Note: It does not check that somebody is there. mod.player(slot) returns None for an empty
            slot and is usually what you want.
        Example:
            first = Player(0)
        """
        ...

    def aiming_at(
        self, distance: "builtins.float" = 9999.0
    ) -> Tuple[Optional[Union["Player", "Entity"]], "builtins.int", "builtins.float"]:
        """Finds what the player looks at.

        Args:
            distance: how far to look, in map units, 9999 if left out
        Returns:
            (what, hit group, distance). what is a Player for a player, an Entity for a thing, and
            None for a wall or when nothing is within reach.
        Example:
            what, hitgroup, distance = player.aiming_at()
            if isinstance(what, Player):
                player.chat("You aim at " + what.name)
        AMXX: get_user_aiming
        """
        ...
    def take_buttons(self, buttons: "builtins.int") -> None:
        """Takes buttons from the player, so that the game does not see them.

        Args:
            buttons: a sum of Button bits, 0 gives all back
        Permission: entities
        Note: The player's own client does not know about it. If you take jump, duck or movement
            keys, the player is pulled back all the time.
        Note: Take ATTACK, ATTACK2, USE and RELOAD.
        Note: It lasts until you give them back, the player leaves, the map ends or your plugin is
            unloaded.
        Example:
            player.take_buttons(Button.ATTACK | Button.ATTACK2)
            # later
            player.take_buttons(0)
        """

    def taken_buttons(self) -> Tuple["builtins.int", "builtins.int"]:
        """Says what the player does with the taken buttons.

        Returns:
            (held, pressed): the taken buttons that are down now, and those pressed since the last
            call. (0, 0) if nothing is taken.
        Permission: entities
        Example:
            held, pressed = player.taken_buttons()
        """

    def sees(self, entity: Union["Entity", "Player"]) -> bool:
        """Says whether the player is told about an entity.

        Args:
            entity: an Entity or a Player
        Returns:
            False if it is hidden from this player with set_sees, else True.
        Permission: entities
        Note: It is not a line of sight check, use can_see for that.
        Example:
            visible = player.sees(other)
        """
        ...
    def set_sees(self, entity: Union["Entity", "Player"], sees: bool = True) -> bool:
        """Hides an entity from this player alone, with its sounds and shots, or shows it again.

        Args:
            entity: an Entity or a Player, not the player
            sees: False hides it, True shows it
        Returns:
            True if it was done.
        Permission: entities
        Example:
            player.set_sees(other, False)
        """

    def observe(self, origin: Vec3, angles: Optional[Vec3] = None, keys: bool = False) -> bool:
        """Takes the player out of the body to fly about freely until the next spawn.

        Args:
            origin: where to start, (x, y, z)
            angles: where to look, (pitch, yaw, roll), None keeps the view
            keys: True lets jump and attack change the view as for the dead
        Returns:
            False if the player has not joined the game yet, else True.
        Permission: entities
        Note: It works on the living and the dead. A living player loses the weapons and drops the
            bomb. No death is counted.
        Example:
            player.observe((0, 0, 200), (30, 0, 0))
        """

    def hears(self, other: "Player") -> bool:
        """Says whether the player gets the voice of another player.

        Args:
            other: the player who talks
        Returns:
            True or False.
        Example:
            if not player.hears(other):
                player.chat("You cannot hear " + other.name)
        AMXX: get_client_listen, FM_Voice_GetClientListening
        """
        ...
    def set_hears(self, other: "Player", listen: bool = True) -> bool:
        """Decides whether the player hears another player.

        Args:
            other: the player who talks
            listen: True to hear, False to not hear
        Returns:
            True if it was done.
        Permission: entities
        Example:
            player.set_hears(other, True)
        AMXX: set_client_listen, FM_Voice_SetClientListening
        """
        ...
    def info(self, key: str) -> str:
        """Reads a key of the player's userinfo.

        Args:
            key: the key, such as "name" or "model"
        Returns:
            The value, or "" if the key is not set.
        Note: The keys that hold passwords (_pw, password and the one of amx_password_field) need
            the permission "admins".
        Example:
            name = player.info("name")
            model = player.info("model")
        AMXX: get_user_info
        """
        ...
    def set_info(self, key: str, value: str) -> None:
        """Sets a key of the player's userinfo.

        Args:
            key: the key
            value: the new value
        Permission: entities
        Note: A key or value the game does not allow raises ValueError.
        Example:
            player.set_info("team_tag", "red")
        AMXX: set_user_info, FM_SetClientKeyValue
        """
        ...
    def set_zoom(self, kind: "builtins.int", keep: bool = False) -> None:
        """Zooms the player's view.

        Args:
            kind: 0 or 1 none, 2 first step, 3 second step, 4 the scope of the AUG and SG552
            keep: True holds the zoom over shots and reloads
        Permission: entities
        Note: Other numbers raise ValueError.
        Example:
            player.set_zoom(2, True)
        AMXX: cs_set_user_zoom
        """
        ...
    def set_flags(self, flags: Union[str, "builtins.int"]) -> None:
        """Gives the player exactly these admin flags.

        Args:
            flags: letters such as "bt", or the bits as a number
        Permission: admins
        Example:
            player.set_flags("bt")
        AMXX: set_user_flags
        """
        ...
    def add_flags(self, flags: Union[str, "builtins.int"]) -> None:
        """Adds admin flags to those the player has.

        Args:
            flags: letters such as "t", or the bits as a number
        Permission: admins
        Example:
            player.add_flags("t")
        AMXX: set_user_flags
        """
        ...
    def remove_flags(self, flags: Union[str, "builtins.int"]) -> None:
        """Takes admin flags away.

        Args:
            flags: letters or bits to take away
        Permission: admins
        Example:
            player.set_flags("bt")
            player.remove_flags("t")
        AMXX: remove_user_flags
        """
        ...
    def set_team_killer(self, on: bool = True, subtract: "builtins.int" = 1) -> None:
        """Marks the player as one who has killed a teammate and takes frags, or clears the mark.

        Args:
            on: True sets the mark, False clears it
            subtract: how many frags to take away, 0 to 1000, 1 if left out
        Permission: entities
        Note: Frags are taken only when on is True.
        Example:
            player.set_team_killer(True, 2)
        AMXX: cs_set_user_tked
        """
        ...

    def tr(self, key: str, *args: Any, **kwargs: Any) -> str:
        """Translates a text key into the player's language.

        Args:
            key: the key of the text
            *args: values for {0}, {1} or %s, %d in the text
            **kwargs: values for {name} places in the text
        Returns:
            The translated text, or the key itself if there is no such text.
        Note: Load the texts with mod.load_lang_toml or mod.load_lang_amxx, at the top of the file
            or later.
        Example:
            player.chat(player.tr("HELLO", name=player.name))
        """
        ...

    def has_flag(self, flag: str) -> bool:
        """Says whether the player has all of these admin flags.

        Args:
            flag: one or more flag letters, such as "t" or "bd"
        Returns:
            True if the player has every letter. False for "".
        Example:
            player.add_flags("t")
            if player.has_flag("t"):
                player.chat("Welcome, VIP")
        AMXX: has_flag, has_all_flags, access
        """
        ...

    def set_lang(self, code: str) -> bool:
        """Sets the language the player's texts are translated to.

        Args:
            code: a language code or name, such as "de" or "german"
        Returns:
            True if the code was taken, else False.
        Example:
            ok = player.set_lang("de")
        """
        ...
    def has_weapon(self, weapon_id: int) -> bool:
        """Says whether the player carries a weapon.

        Args:
            weapon_id: a WeaponId number
        Returns:
            True or False.
        Note: WeaponId.SHIELD finds the shield, as has_shield does. For 0 it is always False.
        Example:
            if player.has_weapon(WeaponId.AK47):
                player.chat("Nice rifle")
        AMXX: user_has_weapon
        """
        ...
    def weapon_clip(self, weapon_id: int = 0) -> int:
        """Reads the rounds in the magazine of a weapon.

        Args:
            weapon_id: a WeaponId number, 0 for the weapon in the hands
        Returns:
            The rounds, or -1 if the player does not carry it.
        Example:
            rounds = player.weapon_clip(WeaponId.USP)
        """
        ...
    def bpammo_of(self, weapon_id: int = 0) -> int:
        """Reads the reserve ammo of a weapon.

        Args:
            weapon_id: a WeaponId number, 0 for the weapon in the hands
        Returns:
            The rounds, or 0 if the player does not carry it.
        Example:
            reserve = player.bpammo_of(WeaponId.USP)
        AMXX: cs_get_user_bpammo, get_user_ammo
        """
        ...

    def set_health(self, hp: float) -> None:
        """Sets the player's health.

        Args:
            hp: the new health, 0 or less kills
        Permission: entities
        Example:
            player.set_health(50)
        AMXX: set_user_health
        """
        ...
    def set_max_health(self, hp: float) -> None:
        """Sets the highest health the game gives back to the player.

        Args:
            hp: a number above 0, others are ignored
        Permission: entities
        Note: It does not change health.
        Example:
            player.set_max_health(150)
        """
        ...
    def set_armor(self, amount: int, kind: int = Armor.VESTHELM) -> None:
        """Sets the player's armor and its kind.

        Args:
            amount: armor points, 0 to 999
            kind: Armor.NONE, KEVLAR or VESTHELM. Left out, it is VESTHELM, and NONE for an amount
                of 0
        Permission: entities
        Example:
            player.set_armor(100, Armor.KEVLAR)
        AMXX: cs_set_user_armor, set_user_armor
        """
        ...
    def set_money(self, amount: int, flash: bool = True) -> None:
        """Sets the player's money.

        Args:
            amount: 0 to 16000, values outside are brought into the range
            flash: True makes the money on the screen flash
        Permission: entities
        Example:
            player.set_money(16000, False)
        AMXX: cs_set_user_money
        """
        ...
    def add_money(self, delta: int, flash: bool = True) -> None:
        """Adds money, or takes it with a negative number.

        Args:
            delta: how much to add
            flash: True makes the money on the screen flash
        Permission: entities
        Note: The result stays within 0 to 16000.
        Example:
            player.add_money(300)
            player.add_money(-100)
        AMXX: cs_set_user_money
        """
        ...
    def set_score(self, frags: int, deaths: int) -> None:
        """Sets frags and deaths on the scoreboard.

        Args:
            frags: kills
            deaths: deaths
        Permission: entities
        Example:
            player.set_score(10, 2)
        AMXX: set_user_frags, cs_set_user_deaths
        """
        ...
    def reset_score(self) -> None:
        """Sets frags and deaths to 0.

        Permission: entities
        Example:
            player.reset_score()
        """
        ...
    def set_team(self, team: Union[str, int], model_class: Optional[int] = None) -> None:
        """Moves the player to a team.

        Args:
            team: Team.T, CT, SPECTATOR or UNASSIGNED, or a text: "t", "ct", "spec"
            model_class: the look of the team, 1 to 4, None keeps the number
        Permission: entities
        Note: The bomb, defuse kit and VIP role are dropped when the new team cannot have them.
        Note: The new team shows in team from a later frame on, not at once.
        Note: Going to the spectators kills a living player, without a frag less. Any other change
            neither kills nor respawns, call respawn after it if you need that.
        Note: A team that does not exist raises ValueError.
        Example:
            player.set_team("t")
        AMXX: cs_set_user_team
        """
        ...

    def give_item(self, item_name: str) -> None:
        """Gives the player a weapon or item.

        Args:
            item_name: with or without its prefix: weapon_ak47 or ak47, item_kevlar,
                item_assaultsuit, item_thighpack, weapon_shield, weapon_c4, ammo_762nato
        Permission: entities
        Note: item_kevlar gives a vest without helmet, also to a player who had a helmet.
        Note: What is given may be seen from a later frame on.
        Note: A name the game does not know raises ValueError.
        Example:
            player.give_item("ak47")
            player.give_item("item_assaultsuit")
        AMXX: give_item
        """
        ...
    def give_custom_weapon(self, id_name: Union[str, "CustomWeapon"]) -> None:
        """Gives the player a custom weapon made with Weapon.custom.

        Args:
            id_name: the id of the custom weapon, or the CustomWeapon itself
        Permission: weapons
        Note: The permission "entities" is enough, too.
        Note: An unknown id gives nothing. A line in the log says so.
        Example:
            player.give_custom_weapon("docs_gun")
        """
        ...
    def strip_weapons(self, keep_knife: bool = False) -> None:
        """Takes all weapons and ammo from the player.

        Args:
            keep_knife: True gives a knife back
        Permission: entities
        Note: The bomb, the defuse kit and the shield go too. Armor stays.
        Example:
            player.strip_weapons(True)
        AMXX: strip_user_weapons
        """
        ...
    def set_weapon_clip(self, weapon_id: int, clip: int) -> None:
        """Sets the rounds in the magazine of a weapon.

        Args:
            weapon_id: a WeaponId number, 0 for the weapon in the hands
            clip: the rounds, not below 0, no upper limit
        Permission: entities
        Note: Nothing happens for a weapon the player does not carry.
        Example:
            player.set_weapon_clip(0, 50)
        AMXX: cs_set_weapon_ammo
        """
        ...
    def set_bpammo(self, weapon_id: int, amount: int) -> None:
        """Sets the reserve ammo of a weapon.

        Args:
            weapon_id: a WeaponId number, 0 for the weapon in the hands
            amount: 0 to 255
        Permission: entities
        Note: Weapons of the same caliber share the reserve.
        Example:
            player.set_bpammo(WeaponId.USP, 100)
        AMXX: cs_set_user_bpammo
        """
        ...
    def set_defuser(self, has: bool = True) -> None:
        """Gives the player a defuse kit, or takes it.

        Args:
            has: True gives, False takes
        Permission: entities
        Example:
            player.set_defuser()
            player.set_defuser(False)
        AMXX: cs_set_user_defuse
        """
        ...
    def set_nvg(self, has: bool = True) -> None:
        """Gives the player night vision goggles, or takes them.

        Args:
            has: True gives, False takes
        Permission: entities
        Example:
            player.set_nvg(True)
        AMXX: cs_set_user_nvg
        """
        ...
    def drop_slot(self, inv_slot: int) -> None:
        """Drops a weapon of an inventory slot.

        Args:
            inv_slot: 0 the weapon in the hands, 1 primary, 2 pistol, 3 knife, 4 grenade, 5 bomb
        Permission: entities
        Note: The knife cannot be dropped. An empty or unknown slot does nothing.
        Example:
            player.drop_slot(2)
        """
        ...

    def slap(self, damage: int = 0, random_dir: bool = True) -> None:
        """Slaps the player: a push, a pain sound, a jolt of the view and some damage.

        Args:
            damage: health to take away, 0 for none
            random_dir: True pushes in a random direction, False always toward +x
        Permission: entities
        Note: Only the living can be slapped. Damage that takes the last health kills.
        Example:
            player.slap(10)
        AMXX: user_slap
        """
        ...
    def slay(self, preserve_frags: bool = False) -> None:
        """Kills the player.

        Args:
            preserve_frags: True leaves the frags, else one is taken away
        Permission: entities
        Note: The death is counted either way.
        Note: alive may show True until a later frame.
        Example:
            player.slay(True)
        AMXX: user_kill
        """
        ...
    def respawn(self) -> None:
        """Brings the player back to life at a spawn point.

        Permission: entities
        Note: Does nothing for spectators and for who still chooses a team or a look.
        Note: A player brought back this way may change the team again.
        Example:
            if not player.alive:
                player.respawn()
        AMXX: cs_user_spawn, spawn
        """
        ...
    def damage(
        self, amount: float, attacker: Optional[Union["Player", int]] = None, bits: int = 0
    ) -> None:
        """Damages the player.

        Args:
            amount: health points, not below 0
            attacker: a Player or slot number who gets the kill, None for nobody
            bits: damage type bits (DMG_ of the original), 0 for plain damage
        Permission: entities
        Note: The damage hooks of plugins run for it.
        Example:
            player.damage(25, other)
        AMXX: fakedamage
        """
        ...

    def set_godmode(self, enabled: bool = True) -> None:
        """Turns damage for the player off or on again.

        Args:
            enabled: True turns godmode on, False off
        Permission: entities
        Note: A respawn ends it.
        Example:
            player.set_godmode()
            player.damage(50)
            player.set_godmode(False)
        AMXX: set_user_godmode
        """
        ...
    def set_noclip(self, enabled: bool = True) -> None:
        """Lets the player fly through walls, or ends that.

        Args:
            enabled: True turns noclip on, False off
        Permission: entities
        Note: A respawn ends it.
        Example:
            player.set_noclip(True)
            player.set_noclip(False)
        AMXX: set_user_noclip
        """
        ...
    def set_maxspeed(self, speed: float) -> None:
        """Sets the player's highest running speed.

        Args:
            speed: units per second, 0 or less gives the speed of the weapon back
        Permission: entities
        Note: The value stays over weapon changes, respawns and new rounds until you set 0.
        Example:
            player.set_maxspeed(320)
        AMXX: set_user_maxspeed
        """
        ...
    def set_gravity(self, gravity: float) -> None:
        """Sets the player's pull of gravity.

        Args:
            gravity: 1.0 is normal, 0.5 half. 0 also means normal, negative values are ignored
        Permission: entities
        Note: A respawn brings it back to 1.0.
        Example:
            player.set_gravity(0.5)
        AMXX: set_user_gravity
        """
        ...
    def set_footsteps(self, silent: bool = True) -> None:
        """Makes the player's steps silent, or audible again.

        Args:
            silent: True for no step sounds, False for normal ones
        Permission: entities
        Note: The field footsteps reads the opposite: True means steps are heard.
        Example:
            player.set_footsteps(True)
        AMXX: set_user_footsteps
        """
        ...
    def set_rendering(
        self,
        fx: int = RenderFx.NONE,
        rgb: Rgb = (255, 255, 255),
        mode: int = RenderMode.NORMAL,
        amount: int = 255,
    ) -> None:
        """Changes how the player is drawn, for example with a glow.

        Args:
            fx: a RenderFx number
            rgb: the colour, (red, green, blue), 0 to 255
            mode: a RenderMode number
            amount: 0 to 255, what it means depends on fx and mode, such as the thickness of the
                glow
        Permission: entities
        Note: Without arguments the player looks normal again.
        Note: It stays over respawns.
        Example:
            player.set_rendering(RenderFx.GLOW_SHELL, (0, 255, 0), RenderMode.NORMAL, 20)
            player.set_rendering()
        AMXX: set_user_rendering
        """
        ...
    view_angles: Vec3
    """Where the player looks, as (pitch, yaw, roll) in degrees. A higher pitch looks further down.

    Note: Use set_angles to turn the player.
    Example:
        pitch, yaw, roll = player.view_angles
    """
    look_dir: Vec3
    """The direction the player looks, a vector of length 1.

    Example:
        ox, oy, oz = player.origin
        dx, dy, dz = player.look_dir
        ahead = (ox + dx * 100, oy + dy * 100, oz + dz * 100)
    """
    view_entity: "Entity"
    """The entity the player looks through, or None for the player's own eyes. Can be set.

    Permission: entities
    Note: Reading and setting need the permission "entities".
    Note: None, or the player, gives the player's own eyes back.
    Note: An entity without a model raises ValueError. It is read as an Entity, also when it is
        another player.
    Example:
        watched = player.view_entity
        player.view_entity = None
    AMXX: attach_view, set_view
    """
    def camera(self, where: Optional[str]) -> bool:
        """Shows the player themself from outside.

        Args:
            where: "behind", "left" (over the shoulder), "above", or None to end it
        Returns:
            True if it was done.
        Permission: entities
        Note: Other words raise ValueError.
        Note: It lasts over a respawn.
        Example:
            player.camera("behind")
            player.camera(None)
        AMXX: set_view
        """
    open_menu: Optional[OpenMenu]
    """The menu the player looks at, an OpenMenu with plugin, title and page, or None.

    Permission: menus
    Note: A menu shown for some seconds is gone here when they are over.
    Example:
        menu = Menu("Shop")
        menu.add_item("Armor")
        player.show_menu(menu)
    AMXX: get_user_menu, player_menu_info
    """
    def close_menu(self) -> bool:
        """Closes the menu the player looks at.

        Returns:
            True if a menu was closed. False if none is open, and for the panels of the game
            ("team", "class", "buy_window").
        Permission: menus
        Note: The callback of the menu hears it as if the player had pressed Exit (key -3).
        Example:
            closed = player.close_menu()
        AMXX: menu_cancel
        """
    def can_hit(self, target: "Player") -> list[int]:
        """Lists the parts of another player that this player's shots can hit.

        Args:
            target: the player who is shot at
        Returns:
            A list of hit groups, 0 to 7. All of them unless a rule of mod.let_hit says else.
        Permission: entities
        Example:
            parts = player.can_hit(other)
        AMXX: get_user_hitzones
        """
    voice: int
    """Voice rules for this player: 0 by the rules of the game, or a sum of 1 nobody hears them, 2
    everybody hears them and 4 they hear everybody. Can be set.

    Permission: entities
    Note: Values are 0 to 7, other numbers raise ValueError. Reading and setting need the permission
        "entities".
    Example:
        player.voice = 1
    AMXX: set_speak, get_speak
    """
    def let_hear(self, other: "Player", yes: Optional[bool]) -> None:
        """Decides whether this player hears the voice of another one, before the voice rules.

        Args:
            other: the player who talks
            yes: True hears, False does not, None leaves it to the rules again
        Permission: entities
        Note: It takes effect within 0.3 seconds and lasts until the player leaves.
        Example:
            player.let_hear(other, True)
            player.let_hear(other, None)
        AMXX: set_client_listen
        """
    def set_model(self, model: str) -> None:
        """Makes the player wear another player model.

        Args:
            model: the name of a folder in models/player, such as "vip", or a file such as
                "models/player/vip/vip.mdl"
        Permission: entities
        Note: A model of your own must be a file the players can get. Precache it while the plugin
            loads, else it may only work from the next map.
        Note: It stays over respawns and rounds.
        Note: A model the server does not have raises ValueError.
        Example:
            player.set_model("vip")
        AMXX: cs_set_user_model
        """
        ...
    def reset_model(self) -> None:
        """Gives the player the model of their team back.

        Permission: entities
        Example:
            player.set_model("vip")
            player.reset_model()
        AMXX: cs_reset_user_model
        """
        ...
    def set_origin(self, origin: Vec3) -> None:
        """Moves the player to a position.

        Args:
            origin: (x, y, z) on the map
        Permission: entities
        Note: Nothing checks whether the place is free.
        Example:
            player.set_origin((100, 0, 40))
        AMXX: set_user_origin
        """
        ...
    def set_velocity(self, velocity: Vec3) -> None:
        """Sets the player's speed and direction.

        Args:
            velocity: (x, y, z) in units per second, positive z is up
        Permission: entities
        Example:
            player.set_velocity((0, 0, 500))
        AMXX: set_user_velocity
        """
        ...
    def leap(self, speed: float = 600.0, up: float = 300.0) -> bool:
        """Makes the player jump the way they look.

        Args:
            speed: forward speed in units per second, -2000 to 2000
            up: upward speed, 0 to 2000
        Returns:
            False if the player is not on the ground, else True.
        Permission: entities
        Example:
            jumped = player.leap(500, 300)
        """
        ...
    def set_angles(self, angles: Vec3) -> None:
        """Turns the player's view.

        Args:
            angles: (pitch, yaw, roll) in degrees, a positive pitch looks down
        Permission: entities
        Example:
            player.set_angles((0, 90, 0))
        """
        ...

    def stats(self, weapon: Optional[int] = None, round: bool = False) -> Stats:
        """Reads what the player did: kills, deaths, shots, hits, damage and more.

        Args:
            weapon: a WeaponId number, None for all weapons
            round: True counts from the last spawn, False the whole map
        Returns:
            A Stats object.
        Example:
            stats = player.stats()
            player.chat("Damage: " + str(stats.damage))
        AMXX: get_user_wstats, get_user_rstats
        """
        ...
    def stats_against(self, other: Optional["Player"] = None) -> Stats:
        """Reads what the player did to another player since the player's last spawn.

        Args:
            other: the player, None for everybody
        Returns:
            A Stats object.
        Example:
            given = player.stats_against(other).damage
        AMXX: get_user_vstats
        """
        ...
    def stats_from(self, other: Optional["Player"] = None) -> Stats:
        """Reads what another player did to this player since this player's last spawn.

        Args:
            other: the player, None for everybody
        Returns:
            A Stats object.
        Example:
            taken = player.stats_from(other).damage
        AMXX: get_user_astats
        """
        ...
    def reset_stats(self) -> None:
        """Sets all of the player's statistics to 0.

        Permission: entities
        Note: It is for every plugin, but not for AMX Mod X plugins.
        Example:
            player.reset_stats()
        AMXX: reset_user_wstats
        """
        ...

    def can_see(self, other: Union["Entity", "Player", int]) -> bool:
        """Says whether no wall is between the player's eyes and another player or entity.

        Args:
            other: a Player, an Entity or an entity number
        Returns:
            True or False.
        Permission: entities
        Note: Where the player looks does not matter.
        Note: It is False for a player who has left.
        Example:
            if player.can_see(other):
                player.chat("I see you, " + other.name)
        AMXX: is_visible
        """
        ...
    def in_view_cone(self, point: Vec3, height: bool = False) -> bool:
        """Says whether a point is inside the player's field of view, walls or not.

        Args:
            point: (x, y, z)
            height: True also checks up and down, else the point may be far above or below
        Returns:
            True or False.
        Permission: entities
        Example:
            seen = player.in_view_cone(other.origin)
        AMXX: is_in_viewcone
        """
        ...

    def chat(self, text: str) -> None:
        """Writes a line in the player's chat.

        Args:
            text: the line, with Color codes if you like
        Permission: messages
        Note: A line longer than 190 bytes is cut.
        Note: Bots get no chat.
        Example:
            player.chat(f"{Color.GREEN}[Info]{Color.DEFAULT} Welcome")
        AMXX: client_print, client_print_color
        """
        ...
    def print(self, text: str) -> None:
        """Writes a line in the player's console.

        Args:
            text: the line
        Permission: messages
        Example:
            player.print("Type /help in the chat")
        AMXX: client_print
        """
        ...
    def center_print(self, text: str) -> None:
        """Shows a text in the middle of the player's screen.

        Args:
            text: the text
        Permission: messages
        Example:
            player.center_print("Round starts soon")
        AMXX: client_print
        """
        ...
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
    ) -> None:
        """Shows a coloured HUD text with a fade.

        Args:
            text: the text
            x: 0.0 left to 1.0 right, -1.0 centers
            y: 0.0 top to 1.0 bottom, -1.0 centers
            channel: 0 to 4, a new text takes the place of the old one on the same channel
            rgba: text colour, 0 to 255 each
            rgba2: second colour of the effect, None uses rgba
            effect: 0 fade, 1 flicker, 2 type out
            fadein: seconds
            hold: seconds the text stays
            fadeout: seconds
            fxtime: seconds of the effect for effect 2
        Permission: messages
        Note: A text over 511 bytes is cut, with a warning in the log.
        Example:
            player.hud("Score: 10", 0.02, 0.2, channel=2, rgba=(0, 255, 0, 255), hold=5.0)
        AMXX: set_hudmessage, show_hudmessage
        """
        ...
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
    ) -> None:
        """Shows a large HUD text (director HUD message).

        Args:
            text: the text
            x: 0.0 to 1.0, -1.0 centers
            y: 0.0 to 1.0, -1.0 centers
            rgb: text colour
            effect: 0 fade, 1 flicker, 2 type out
            fadein: seconds
            hold: seconds the text stays
            fadeout: seconds
            fxtime: seconds of the effect for effect 2
        Permission: messages
        Note: A text over 127 bytes is cut, with a warning in the log.
        Example:
            player.dhud("FIGHT!", -1.0, 0.3, rgb=(255, 0, 0), hold=3.0)
        AMXX: set_dhudmessage, show_dhudmessage
        """
        ...
    def show_motd(self, title: str, body: str) -> None:
        """Opens a window with a title and a text.

        Args:
            title: the title of the window
            body: the text of the window
        Permission: messages
        Note: A text over 1535 bytes is cut, with a warning in the log.
        Example:
            player.show_motd("Rules", "No camping. Have fun.")
        AMXX: show_motd
        """
        ...
    def screen_fade(
        self,
        duration: float = 0.5,
        hold: float = 0.1,
        flags: int = 0,
        rgba: Rgba = (0, 0, 0, 128),
    ) -> None:
        """Fades the player's screen to a colour.

        Args:
            duration: seconds the fade takes
            hold: seconds it stays
            flags: 0 fades from the colour to clear, 1 to the colour, 2 modulate, 4 stay
            rgba: colour and strength, 0 to 255 each
        Permission: messages
        Example:
            player.screen_fade(1.0, 0.5, rgba=(255, 0, 0, 100))
        """
        ...
    def screen_shake(
        self, amplitude: float = 4.0, duration: float = 1.0, frequency: float = 32.0
    ) -> None:
        """Shakes the player's screen.

        Args:
            amplitude: how far it shakes, at most 16
            duration: seconds, at most 16
            frequency: how fast it shakes, 32 if left out, at most 256
        Permission: messages
        Example:
            player.screen_shake(8.0, 1.5)
        """
        ...
    def plain_hud(
        self,
        text: str,
        x: float = -1.0,
        y: float = 0.02,
        *,
        rgb: Rgb = (255, 176, 0),
        channel: int = 4,
    ) -> None:
        """Shows a HUD text without effects that stays until it is replaced.

        Args:
            text: the text, "" takes it away
            x: 0.0 to 1.0, -1.0 centers
            y: 0.0 to 1.0
            rgb: text colour
            channel: 1 to 4
        Permission: messages
        Note: Another channel number raises ValueError.
        Note: It stays until the next text on the channel, the end of the map, or until the plugin
            is paused or unloaded.
        Example:
            player.plain_hud("Lives: 3", 0.02, 0.9, rgb=(0, 255, 255), channel=3)
        """
        ...
    def bar_time(self, seconds: int) -> None:
        """Shows a progress bar that fills in the given time.

        Args:
            seconds: whole seconds, 0 removes the bar
        Permission: messages
        Example:
            player.bar_time(5)
        """
        ...
    def show_menu(self, menu: Menu, page: int = 0, time: int = -1) -> int:
        """Shows a menu to the player.

        Args:
            menu: a Menu
            page: the page to show, from 0
            time: seconds it stays on the screen, -1 until a key is pressed, at most 127
        Returns:
            The number of the menu.
        Permission: menus
        Note: The callback gets (player, key, info). key counts the items from 0, Exit gives -3.
        Note: When the time is over the callback gets key -3, as for Exit.
        Example:
            def picked(who, key, info):
                who.chat("You picked " + info)

            menu = Menu("Shop", picked)
            menu.add_item("Armor", "armor")
            player.show_menu(menu)
        AMXX: menu_display, show_menu
        """
        ...
    def emit_sound(
        self,
        sample: str,
        channel: int = 0,
        volume: float = 1.0,
        attenuation: float = 0.8,
        pitch: int = 100,
    ) -> None:
        """Plays a sound that comes from the player.

        Args:
            sample: a file below sound/
            channel: 0 to 7. A new sound ends the one before on the same channel, except on 0
            volume: 0.0 to 1.0
            attenuation: 0 is heard everywhere, 4 only close by
            pitch: 1 to 255, 100 is normal
        Permission: sound
        Note: Precache your own sounds with mod.precache_sound while the plugin loads. A sound that
            is not precached raises ValueError.
        Example:
            player.emit_sound("weapons/ak47-1.wav", volume=0.5, pitch=120)
        AMXX: emit_sound
        """
    def kick(self, reason: str = "") -> None:
        """Removes the player from the server.

        Args:
            reason: the text the player is shown, "" for none
        Permission: commands
        Example:
            player.kick("AFK too long")
        """
        ...


class Fields:
    """Holds what a hook is about, field by field, in `ev.fields`: the command in `run_usercmd`, the
    client's own data in `update_client_data`, the data of one entity in `add_to_full_pack`.

    Permission: entities
    Note: Changes work in `run_usercmd` pre, `update_client_data` post and `add_to_full_pack` post.
        In the pre phase of the last two, reading raises `RuntimeError`; in `run_usercmd` post,
        writing does.
    Example:
        @mod.hook("run_usercmd", phase="pre")
        def no_jump(ev):
            ev.fields.buttons &= ~Button.JUMP
    AMXX: get_uc, set_uc, get_cd, set_cd, get_es, set_es
    """

    def __getattr__(self, name: str) -> Any:
        """Gives one field of the current hook by name.

        Args:
            name: field name
        Returns:
            The value: a number, text, tuple of three numbers or list. `ValueError` for a name the
            hook does not have, `RuntimeError` in a hook or phase without fields.
        Permission: entities
        Note: `run_usercmd`: lerp_msec, msec, viewangles, forwardmove, sidemove, upmove, lightlevel,
            buttons, impulse, weaponselect, impact_index, impact_position.
        Note: `update_client_data`: origin, velocity, viewmodel, punchangle, flags, waterlevel,
            view_ofs, health, in_duck, weapons, time_step_sound, duck_time, swim_time,
            waterjumptime, maxspeed, fov, weaponanim, weapon_id, ammo_shells, ammo_nails,
            ammo_cells, ammo_rockets, next_attack, pushmsec, deadflag, physinfo, iuser1 to iuser4,
            fuser1 to fuser3, vuser2 to vuser4.
        Note: `add_to_full_pack`: entity_type, number, origin, angles, modelindex, sequence, frame,
            colormap, skin, solid, effects, scale, eflags, rendermode, renderamt, rendercolor,
            renderfx, movetype, animtime, framerate, body, controller, blending, mins, maxs, aiment,
            owner, friction, gravity, spectator, weaponmodel, gaitsequence, basevelocity, usehull,
            startpos, endpos, impacttime, starttime, iuser4.
        Example:
            @mod.hook("update_client_data", phase="post")
            def watch(ev):
                speed = ev.fields.maxspeed
        """
        ...
    def __setattr__(self, name: str, value: Any) -> None:
        """Changes one field of the current hook.

        Args:
            name: field name
            value: of the same kind as the field; a model can be given by its name
        Returns:
            Nothing. `RuntimeError` when the phase is too late, `ValueError` for a wrong name or
            value.
        Permission: entities
        Note: What the original client cannot draw is refused.
        Example:
            @mod.hook("add_to_full_pack", phase="post", only="player")
            def glow(ev):
                ev.fields.renderfx = RenderFx.GLOW_SHELL
        """
        ...

class Event:
    """Holds what a hook is about; the function registered with `@mod.hook` gets one.

    Note: Which fields are there depends on the hook. A name the hook does not have raises
        `AttributeError`.
    Note: In the hooks about one player (`player_spawn`, `player_respawn`, `player_pre_think`,
        `player_post_think`, `player_jump`, `player_duck`, `player_reset_max_speed`,
        `client_connect`, `client_put_in_server`, `client_disconnect`, `client_userinfo_changed`,
        `run_usercmd`, `post_usercmd`, `update_client_data`, `get_weapon_data`, `add_to_full_pack`)
        a name the event lacks is read from the `Player`: `ev.health` is `ev.player.health`, and
        `ev.damage` there is the method of the player.
    Note: Only the fields that say so can be changed, in the pre phase unless named otherwise. The
        change stays unless the hook returns `HookAction.SUPERCEDE`. Setting any other name raises
        `AttributeError`.
    Note: `ev.health = 7` is such an error. Use `ev.player.health = 7`.
    Example:
        @mod.hook("player_say", phase="pre")
        def heard(ev):
            mod.log(ev.player.name, ev.message)
    """

    hook: int
    """Holds the `HookId` number of the hook. Filled in every hook."""
    phase: int
    """Holds the phase, 0 (`HookPhase.PRE`) or 1 (`HookPhase.POST`). Filled in every hook."""

    slot: int
    """Holds the player's slot, 0 to 31. Filled in the hooks that have `player` (except `entity_use`);
    in `user_message` -1 means everybody; in `add_to_full_pack` it is the viewer. It cannot be set.

    Note: In the bomb hooks and `weapon_box_dropped` it is -1 when there is no player.
    """
    player: Player
    """Holds the `Player` the hook is about. Filled in `player_spawn`, `player_respawn`,
    `player_pre_think`, `player_post_think`, `player_jump`, `player_duck`, `player_reset_max_speed`,
    `client_connect`, `client_put_in_server`, `client_disconnect`, `client_userinfo_changed`,
    `run_usercmd`, `post_usercmd`, `update_client_data`, `get_weapon_data`, `add_to_full_pack`,
    `client_command`, `client_authorized`, `client_cvar_value`, `player_say`, `menu_select`,
    `can_buy_item`, `buy_attempt`, `can_have_player_item`, `weapon_deploy`, `weapon_primary_attack`,
    `weapon_secondary_attack`, `weapon_reload`, `weapon_idle`, `weapon_holster`, `weapon_animation`,
    `player_blind`, `team_change`, `spawn_point`, `weapon_box_dropped`, `grenade_throw`,
    `hostage_touched`, `hostage_rescued`, `bomb_planting`, `bomb_planted`, `bomb_defusing`,
    `bomb_defused`, `bomb_exploded`, `user_message`, and `entity_use` when a player uses. It cannot
    be set.

    Note: In `add_to_full_pack` it is the player who is told (the viewer).
    Note: `None` when there is no player: `user_message` to everybody, a box or bomb without an
        owner.
    """
    victim: Player
    """Holds the `Player` who is hurt or killed. Filled in `player_take_damage`, `player_killed`,
    `player_death`, `player_trace_attack`. It cannot be set.
    """
    attacker: Optional[Player]
    """Holds who did it: a `Player`, or `None` for the world. Filled in `player_take_damage`,
    `player_killed`, `player_death`, `player_trace_attack`, `player_blind`; in `entity_take_damage`
    it is an `Entity` or `None`. It cannot be set.
    """
    killer: Optional[Player]
    """Holds the `Player` who killed, the same as `attacker`, or `None`. Filled in `player_killed`,
    `player_death`. It cannot be set.
    """
    player_a: Player
    """Holds the first of the two players. Filled in `players_should_collide`. It cannot be set."""
    player_b: Player
    """Holds the second of the two players. Filled in `players_should_collide`. It cannot be set."""
    slot_a: int
    """Holds the slot of `player_a`. Filled in `players_should_collide`. It cannot be set."""
    slot_b: int
    """Holds the slot of `player_b`. Filled in `players_should_collide`. It cannot be set."""
    damage: float
    """Holds the damage in health points. Filled in `player_take_damage`, `player_trace_attack`,
    `entity_take_damage`, `bullet`. Can be changed in the pre phase of the first three; in `bullet`
    it cannot be set.

    Note: In `player_trace_attack` it is before armor and hit group.
    Note: In the post phase of `player_take_damage` it is the damage really taken.
    Note: A hostage loses 1.75 times the value of `entity_take_damage`.
    Example:
        @mod.hook("player_take_damage", phase="pre")
        def half(ev):
            ev.damage = ev.damage / 2
    """
    hitgroup: int
    """Holds the body part that was hit: 0 generic, 1 head, 2 chest, 3 stomach, 4 left arm, 5 right
    arm, 6 left leg, 7 right leg, 8 shield. Filled in `player_take_damage`, `player_killed`,
    `player_death`, `player_trace_attack`, `bullet`. Can be changed only in `player_trace_attack`
    pre.

    Note: The change counts for the damage and for the headshot in the death notice.
    Example:
        @mod.hook("player_trace_attack", phase="pre")
        def no_headshots(ev):
            if ev.hitgroup == 1:
                ev.hitgroup = 2
    """
    weapon_id: int
    """Holds a `WeaponId` number, 0 when there is none. Filled in `player_take_damage`,
    `player_killed`, `player_death`, `can_have_player_item`, `grenade_throw`, `weapon_box_dropped`,
    `bullet`, `weapon_deploy`, `weapon_primary_attack`, `weapon_secondary_attack`, `weapon_reload`,
    `weapon_idle`, `weapon_holster`, `weapon_animation`. It cannot be set.

    Note: In the damage and kill hooks it is the weapon the attacker holds at that moment, which for
        a grenade may be another one.
    """
    weapon_name: str
    """Holds the name of what killed, as the death notice shows it, such as `ak47`, `knife` or
    `grenade`. Filled in `player_killed`, `player_death`. It cannot be set.
    """
    damage_bits: int
    """Holds the kind of damage as `DMG_` bits: 2 bullet, 4 slash, 32 fall, 64 blast, 16384 drown,
    16777216 grenade. Filled in `player_take_damage`, `player_trace_attack`, `entity_take_damage`.
    It cannot be set.
    """
    team_attack: bool
    """Holds True when the attacker is in the victim's team. Filled in `player_take_damage`. It cannot
    be set.
    """
    headshot: bool
    """Holds True when the last hit was on the head. Filled in `player_killed`, `player_death`. It
    cannot be set.
    """
    team_kill: bool
    """Holds True when a player killed someone of their own team. Filled in `player_killed`,
    `player_death`. It cannot be set.
    """
    buttons: int
    """Holds the `Button` bits of the command. Filled in `player_pre_think`, `run_usercmd`,
    `post_usercmd`. It cannot be set; change `ev.fields.buttons` in `run_usercmd`.
    """
    oldbuttons: int
    """Holds the `Button` bits of the command before. Filled in `player_pre_think`. It cannot be set.
    """
    should_collide: bool
    """Holds whether the two players block each other. Filled in `players_should_collide`. Can be
    changed.

    Example:
        @mod.hook("players_should_collide", phase="pre")
        def no_team_blocking(ev):
            if ev.player_a.team == ev.player_b.team:
                ev.should_collide = False
    """
    item_id: int
    """Holds the number of the item; for weapons it is the `WeaponId`. Filled in `can_buy_item`,
    `buy_attempt`. It cannot be set.
    """
    price: int
    """Holds the price in dollars. Filled in `can_buy_item`. Can be changed in the pre phase.

    Example:
        @mod.hook("can_buy_item", phase="pre")
        def cheap_awp(ev):
            if ev.item_id == WeaponId.AWP:
                ev.price = 1000
    """
    team_only: bool
    """Holds True for team chat. Filled in `player_say`. It cannot be set."""
    message: str
    """Holds the chat line. Filled in `player_say`. Can be changed in the pre phase.

    Example:
        @mod.hook("player_say", phase="pre")
        def polite(ev):
            ev.message = ev.message.replace("noob", "friend")
    """
    menu_id: int
    """Holds the number of the menu, 0 for the menus of the game. Filled in `menu_select`. It cannot be
    set.
    """
    item_index: int
    """Holds which entry was chosen, from 0; for the menus of the game it is the key that was pressed.
    Filled in `menu_select`. It cannot be set.
    """
    info: str
    """Holds the `info` text given to the menu entry. Filled in `menu_select`. It cannot be set."""
    round_num: int  # the round that starts, 1 for the first of a match
    """Holds the number of the round that starts, 1 for the first of a match. Filled in `round_start`.
    It cannot be set.
    """
    winner: int
    """Holds who won: 0 draw, 1 terrorists, 2 counter-terrorists. Filled in `round_end`. It cannot be
    set.
    """
    reason: int
    """Holds why the round ends: 1 target bombed, 2 VIP escaped, 3 VIP assassinated, 4 terrorists
    escaped, 5 escape prevented, 6 escaping terrorists killed, 7 bomb defused, 8 CTs win, 9
    terrorists win, 10 draw, 11 hostages rescued, 12 target saved, 13 hostages not rescued, 14
    terrorists not escaped, 15 VIP not escaped, 16 game commencing, 0 other. Filled in `round_end`.
    It cannot be set.
    """
    bonus: int
    """Holds the money reward that comes with this way of ending, often 0. Filled in `round_end`. It
    cannot be set.
    """
    origin: Vec3
    """Holds the place of the bomb or of the player doing it, in map units. Filled in `bomb_planting`,
    `bomb_planted`, `bomb_defusing`, `bomb_defused`, `bomb_exploded`. It cannot be set.

    Note: In the hooks about one player, `ev.origin` is the player's position.
    """
    has_kit: bool
    """Holds True when the defuser has a defuse kit; False while planting and exploding. Filled in
    `bomb_planting`, `bomb_planted`, `bomb_defusing`, `bomb_defused`, `bomb_exploded`. It cannot be
    set.
    """
    ent_index: Optional[int]
    """Holds the number of an entity. Filled in `spawn_entity`, `map_key_values`, `hostage_touched`,
    `hostage_rescued`, `grenade_throw`, `add_to_full_pack`. It cannot be set.

    Note: In `grenade_throw` pre it is `None`: the grenade does not exist yet.
    """
    command: str
    """Holds the name of the command, the first word. Filled in `client_command`, `server_command`. It
    cannot be set.
    """
    arg1: str
    """Holds the first argument of a command as text. Filled in `client_command`, `server_command`. It
    cannot be set.

    Note: In `think`, `freeze_time_end`, `server_deactivate`, `rewound` and the `eng_` hooks, `arg1`
        is a number without a fixed meaning.
    """
    args: str
    """Holds the whole command line, the command included, such as `jointeam 2`. Filled in
    `client_command`, `server_command`. It cannot be set.
    """
    frametime: float
    """Holds the length of the server frame in seconds. Filled in `start_frame`. It cannot be set.
    """
    fields: "Fields"
    """Holds the `Fields` of the hook. Filled in `run_usercmd`, `update_client_data`,
    `add_to_full_pack`. Its own fields can be changed, see `Fields`.

    Permission: entities
    """
    sample: str
    """Holds the sound file, such as `weapons/ak47-1.wav`. Filled in `entity_sound`, `eng_emit_sound`.
    It cannot be set.
    """
    channel: int
    """Holds the sound channel. Filled in `entity_sound`, `eng_emit_sound`. It cannot be set."""
    volume: float
    """Holds the volume, 0.0 to 1.0. Filled in `entity_sound`, `eng_emit_sound`. It cannot be set.
    """
    attenuation: float
    """Holds how fast the sound fades with distance; 0 is heard everywhere. Filled in `entity_sound`,
    `eng_emit_sound`. It cannot be set.
    """
    pitch: int
    """Holds the pitch, 100 is normal. Filled in `entity_sound`, `eng_emit_sound`. It cannot be set.
    """
    seconds: float
    """Holds a length of time in seconds: how far the game went back, or how long the blinding fades.
    Filled in `rewound`, `player_blind`. It cannot be set.
    """
    map_name: str
    """Holds the name of the map. Filled in `server_activate`. It cannot be set."""
    max_clients: int
    """Holds the number of player slots. Filled in `server_activate`. It cannot be set."""
    classname: str
    """Holds the class name of the entity. Filled in `spawn_entity`, `map_key_values`, `entity_use`,
    `set_model`, `entity_sound`, `add_to_full_pack`. It cannot be set.
    """
    ent_a: int
    """Holds the number of the first entity: the one that touches or pushes. Filled in `touch`,
    `blocked`. It cannot be set.
    """
    ent_b: int
    """Holds the number of the second entity. Filled in `touch`, `blocked`. It cannot be set."""
    send_weapons: bool
    """Holds True when the client predicts its weapons itself. Filled in `update_client_data`,
    `get_weapon_data`, `add_to_full_pack`. It cannot be set.
    """
    viewmodel: Optional[int]
    """Holds the model number of what the player sees in the hands; `None` in the pre phase. Filled in
    `update_client_data`. Can be changed in both phases, with a model index of 0 or more.

    Example:
        @mod.hook("update_client_data", phase="post")
        def empty_hands(ev):
            ev.viewmodel = 0
    """
    fov: Optional[float]
    """Holds the field of view in degrees; `None` in the pre phase. Filled in `update_client_data`. Can
    be changed in both phases.

    Example:
        @mod.hook("update_client_data", phase="post")
        def narrow_view(ev):
            ev.fov = 60.0
    """
    has_data: Optional[bool]
    """Holds whether weapon data is sent; `None` in the pre phase. Filled in `get_weapon_data`. Can be
    changed in both phases.
    """
    viewer: int
    """Holds the slot of the player who is told. Filled in `add_to_full_pack`. It cannot be set."""
    hostflags: int
    """Holds the flags of the client as the server passes them; bit 1 means the client predicts its
    weapons. Filled in `add_to_full_pack`. It cannot be set.
    """
    in_pvs: bool
    """Holds True when the entity can potentially be seen by the viewer. Filled in `add_to_full_pack`.
    It cannot be set.
    """
    is_self: bool
    """Holds True when the entity is the viewer. Filled in `add_to_full_pack`. It cannot be set."""
    included: Optional[bool]
    """Holds whether the entity is sent to the viewer; `None` in the pre phase. Filled in
    `add_to_full_pack`. Can be changed in both phases.

    Example:
        @mod.hook("add_to_full_pack", phase="post", only="player")
        def hide_others(ev):
            if not ev.is_self and ev.included:
                ev.included = False
    """
    msec: int
    """Holds the length of the command in milliseconds. Filled in `run_usercmd`, `post_usercmd`. It
    cannot be set.
    """
    victim_slot: int
    """Holds the slot of the victim. Filled in `player_take_damage`, `player_trace_attack`. It cannot
    be set.
    """
    attacker_slot: int
    """Holds the slot of the attacker, -1 when no player did it. Filled in `player_take_damage`,
    `player_trace_attack`, `player_blind`. It cannot be set.
    """
    direction: Vec3
    """Holds the direction of the shot as a vector of length 1. Filled in `player_trace_attack`. It
    cannot be set.
    """
    anim: int
    """Holds the number of the weapon animation. Filled in `weapon_animation`. It cannot be set."""
    predicted: bool
    """Holds True when the owner's client plays the animation itself and is not sent it. Filled in
    `weapon_animation`. It cannot be set.
    """
    alpha: int
    """Holds how strong the white is, 0 to 255. Filled in `player_blind`. It cannot be set."""
    hold: float
    """Holds how long the screen stays white, in seconds. Filled in `player_blind`. It cannot be set.
    """
    old_team: int
    """Holds the team before, a `Team` number. Filled in `team_change`. It cannot be set."""
    team: int
    """Holds a `Team` number: the new team, or the team that spawns. Filled in `team_change`,
    `spawn_point`. It cannot be set.
    """
    spot: Union["Entity", int, None]
    """Holds `None` when the hook starts; set it to choose where the player spawns. Filled in
    `spawn_point`. Can be set to an entity or its number. The world and players are not accepted.

    Example:
        @mod.hook("spawn_point", phase="pre")
        def choose(ev):
            spots = mod.entities("info_player_start")
            if spots:
                ev.spot = spots[0]
    """
    entity: "Entity"
    """Holds the `Entity` the hook is about, or `None`. Filled in `think`, `touch`, `blocked`,
    `entity_use`, `set_model`, `entity_sound`, `eng_emit_sound`, `weapon_box_dropped`,
    `entity_take_damage`, `bullet`. It cannot be set.

    Note: In `add_to_full_pack`, `ev.entity` and `ev.origin` are the viewer's; the entity that is
        sent is `ev.ent_index`.
    Note: In `bullet` it is `None` for the world.
    Note: In the hooks about one player, `ev.entity` is the player's own entity.
    """
    other: "Entity"
    """Holds the second `Entity`: what is touched or what blocks. Filled in `touch`, `blocked`. It
    cannot be set.
    """
    inflictor: Optional["Entity"]
    """Holds the `Entity` that did the damage, or `None`. Filled in `entity_take_damage`. It cannot be
    set.
    """
    shooter: "Entity"
    """Holds the `Entity` that fired. Filled in `bullet`. It cannot be set."""
    takes_damage: bool
    """Holds True when the game hurts such an entity at all. Filled in `entity_take_damage`. It cannot
    be set.
    """
    start: Vec3
    """Holds where the bullet started, in map units. Filled in `bullet`. It cannot be set."""
    end: Vec3
    """Holds where it hit, in map units. Filled in `bullet`. It cannot be set."""
    normal: Vec3
    """Holds the direction out of the surface that was hit. Filled in `bullet`. It cannot be set."""
    authid: str
    """Holds the Steam id, `BOT` for a bot or `STEAM_ID_PENDING` when it is not known. Filled in
    `client_authorized`. It cannot be set.
    """
    request: int
    """Holds the number of the question. Filled in `client_cvar_value`. It cannot be set."""
    cvar: str
    """Holds the name of the cvar. Filled in `client_cvar_value`, `cvar_changed`. It cannot be set.
    """
    value: str
    """Holds the client's answer as text; in `entity_use` the number given with the use. Filled in
    `client_cvar_value`, `entity_use`. It cannot be set.
    """
    old: str
    """Holds the value before, as text. Filled in `cvar_changed`. It cannot be set."""
    new: str
    """Holds the value now, as text. Filled in `cvar_changed`. It cannot be set."""
    name: str
    """Holds the message name in `user_message` and the client's name in `client_connect`. Filled in
    `user_message`, `client_connect`. It cannot be set.

    Note: In the other hooks about one player, `ev.name` is the player's name.
    """
    place: Optional[Vec3]
    """Holds where the message is seen or heard, or `None`. Filled in `user_message`. It cannot be set.
    """
    values: list[Union[int, float, str]]
    """Holds the values of the message as a list of numbers and texts. Filled in `user_message`.
    Changing the list has no effect; use `mod.set_message_value`.
    """
    keys: dict[str, str]
    """Holds the keys of the map entity as a dict of texts. Filled in `map_key_values`. Changing the
    dict has no effect; use `mod.set_map_key`.
    """
    activator: Optional["Entity"]
    """Holds the `Entity` that started the use, or `None`. Filled in `entity_use`. It cannot be set.
    """
    caller: Optional["Entity"]
    """Holds the `Entity` that passes the use on, or `None`. Filled in `entity_use`. It cannot be set.
    """
    use_type: int
    """Holds the kind of use: 0 off, 1 on, 2 set, 3 toggle. Filled in `entity_use`. It cannot be set.
    """
    model: str
    """Holds the model name. Filled in `set_model`. It cannot be set.

    Note: In the hooks about one player, `ev.model` is the player's model.
    """
    line: str
    """Holds the log line. Filled in `log_event`. It cannot be set."""
    parts: list[str]
    """Holds the line split at quotes and brackets, as a list of texts. Filled in `log_event`. It
    cannot be set.
    """


class Vfx:
    """Sends short visual effects to the clients. Use it as `vfx` or `mod.vfx`."""

    def shockwave_ring(
        self,
        origin: Vec3,
        radius: float = 200.0,
        rgba: Rgba = (0, 200, 255, 255),
        life: int = 10,
        width: int = 16,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Draws a ring that grows from a point.

        Args:
            origin: center
            radius: radius in map units that the ring reaches when it ends
            rgba: color and brightness: a tuple `(r, g, b, a)` or `(r, g, b)` of 0..255, or a number
                `0xRRGGBBAA`
            life: time in tenths of a second, 1..255
            width: line width, 1..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.shockwave_ring(player.origin, radius=300, rgba=(255, 80, 0, 255), life=5)
        """
        ...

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
    ) -> None:
        """Draws a beam between two points.

        Args:
            start: one end
            end: other end
            rgba: color and brightness: a tuple `(r, g, b, a)` or `(r, g, b)` of 0..255, or a number
                `0xRRGGBBAA`
            life: time in tenths of a second, 1..255
            width: width, 1..255
            noise: how jagged it is, 0..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            aim = (player.origin[0] + 500, player.origin[1], player.origin[2])
            vfx.laser_beam(player.origin, aim, rgba=(0, 255, 0, 200), life=20)
        """
        ...

    def follow_trail(
        self,
        ent_index: Union[Player, Entity, int],
        rgba: Rgba = (0, 255, 0, 255),
        life: int = 15,
        width: int = 6,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Draws a trail behind an entity or a player that moves.

        Args:
            ent_index: the `Player`, `Entity` or entity number to follow
            rgba: color and brightness: a tuple `(r, g, b, a)` or `(r, g, b)` of 0..255, or a number
                `0xRRGGBBAA`
            life: how long the trail stays, in tenths of a second, 1..255
            width: width, 1..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen.
        Note: Without `slot` every player gets it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.follow_trail(player, rgba=(0, 0, 255, 255), life=30, width=8)
        """
        ...

    def kill_beam(
        self,
        ent_index: Union[Player, Entity, int],
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Removes the beams and trails of an entity.

        Args:
            ent_index: the `Player`, `Entity` or entity number
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen.
        Note: Without `slot` every player gets it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.follow_trail(player)
            vfx.kill_beam(player)
        """
        ...

    def aura_light(
        self,
        origin: Vec3,
        radius: int = 20,
        rgb: Rgb = (255, 215, 0),
        life: int = 10,
        decay: int = 15,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Lights the surroundings of a point for a short time.

        Args:
            origin: where the light is
            radius: radius in tens of map units, 1..255. 20 is 200 units
            rgb: color: a tuple of 0..255 or a number `0xRRGGBB`
            life: time in tenths of a second, 1..255
            decay: how fast it shrinks, in tens of units per second, 0..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.aura_light(player.origin, radius=30, rgb=(255, 215, 0), life=20)
        """
        ...

    def sparks(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None:
        """Makes sparks fly at a point.

        Args:
            origin: where
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.sparks(player.origin)
        """
        ...

    def implosion(
        self,
        origin: Vec3,
        radius: int = 100,
        count: int = 20,
        life: int = 10,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Shows particles that rush into a point.

        Args:
            origin: where they meet
            radius: how far out they start, 1..255 units
            count: how many, 1..255
            life: time in tenths of a second, 1..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.implosion(player.origin, radius=150, count=40)
        """
        ...

    def teleport_splash(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None:
        """Shows the teleport effect.

        Args:
            origin: where
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.teleport_splash(player.origin)
        """
        ...

    def lava_splash(
        self, origin: Vec3, *, slot: Optional[Union[Player, int]] = None
    ) -> None:
        """Shows the lava splash effect.

        Args:
            origin: where
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.lava_splash(player.origin)
        """
        ...

    def explosion(
        self,
        origin: Vec3,
        scale: int = 30,
        flags: int = 0,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Shows an explosion with its sound, without damage.

        Args:
            origin: where
            scale: size of the picture in tenths, 1..255
            flags: a sum of 1 not additive, 2 no lights, 4 no sound, 8 no particles. 0 by default
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It does no damage. For damage use `mod.radius_damage`.
        Note: Without `slot` only players who can hear the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.explosion(player.origin, scale=40, flags=4)
        """
        ...

    def blood_stream(
        self,
        origin: Vec3,
        direction: Vec3,
        color: int = 70,
        speed: int = 120,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Shows a spray of blood.

        Args:
            origin: where it starts
            direction: direction of the spray
            color: palette color, 0..255. 70 is red
            speed: how strong, 0..255
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: It is only an effect on the screen. It hurts nobody.
        Note: Without `slot` only players who can see the place get it.
        Note: Cannot be called while the plugin is loading.
        Example:
            vfx.blood_stream(player.origin, (0, 0, 1), speed=200)
        """
        ...

    def world_decal(
        self,
        origin: Vec3,
        decal_name: str,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Puts a decal on the world.

        Args:
            origin: a point on a surface
            decal_name: name of a decal of the game, such as `{shot1`
            slot: a `Player` or slot number who alone sees it, `None` (default) for the usual
                audience. Keyword only. Anything else raises `TypeError`
        Permission: vfx
        Note: A name the game does not have gives the first decal.
        Note: Without `slot` every player gets it.
        Note: Cannot be called while the plugin is loading.
        Example:
            o = player.origin
            floor = mod.trace_line(o, (o[0], o[1], o[2] - 200), ignore=1)
            vfx.world_decal(floor.end, "{shot1")
        """
        ...


class Storage:
    """Keeps texts under keys for this plugin. They stay over reloads of the plugin, and over restarts
    when the server has a data folder. Use it as `mod.storage`.

    Permission: storage
    Note: Every value is stored as text: `5` comes back as `"5"`.
    Note: Cannot be used while the plugin is loading.
    Example:
        wins = int(mod.storage.get(player.steamid, 0))
        mod.storage[player.steamid] = wins + 1
    AMXX: nvault_open, set_vaultdata
    """

    def get(self, key: str, default: Any = None) -> Any:
        """Reads a value.

        Args:
            key: a key of 1 to 128 bytes without control characters
            default: what comes back when there is no value, `None` by default
        Returns:
            The text, or `default`.
        Permission: storage
        Example:
            assert mod.storage.get("motd", "none yet") == "none yet"
        AMXX: nvault_get, get_vaultdata
        """
        ...
    def set(self, key: str, value: Any) -> None:
        """Writes a value as text.

        Args:
            key: a key of 1 to 128 bytes without control characters
            value: any value, turned into text
        Permission: storage
        Note: A key that breaks the rules is not kept, with a warning in the server log. No
            exception is raised.
        Example:
            mod.storage.set("best", 42)
            assert mod.storage.get("best") == "42"
        AMXX: nvault_set, set_vaultdata
        """
        ...
    def delete(self, key: str) -> bool:
        """Removes a value.

        Args:
            key: a key of 1 to 128 bytes without control characters
        Returns:
            `True` if it was there, else `False`.
        Permission: storage
        Example:
            mod.storage.set("tmp", 1)
            assert mod.storage.delete("tmp")
            assert not mod.storage.delete("tmp")
        AMXX: nvault_remove, remove_vaultdata
        """
        ...
    def keys(self) -> list[str]:
        """Lists the keys of this plugin, sorted.

        Returns:
            A list of texts.
        Permission: storage
        Example:
            mod.storage.set("b", 1)
            mod.storage.set("a", 2)
            assert mod.storage.keys() == ["a", "b"]
        """
        ...
    def items(self) -> list[Tuple[str, str]]:
        """Lists the keys with their values, sorted by key.

        Returns:
            A list of `(key, value)` tuples.
        Permission: storage
        Example:
            mod.storage.set("a", 1)
            for key, value in mod.storage.items():
                print(key, value)
            assert mod.storage.items() == [("a", "1")]
        """
        ...
    def __getitem__(self, key: str) -> str:
        """Reads a value with `mod.storage[key]`.

        Args:
            key: a key of 1 to 128 bytes without control characters
        Returns:
            The text. A `KeyError` if there is no value.
        Permission: storage
        Example:
            mod.storage["a"] = 1
            assert mod.storage["a"] == "1"
        """
        ...
    def __setitem__(self, key: str, value: Any) -> None:
        """Writes a value with `mod.storage[key] = value`.

        Args:
            key: a key of 1 to 128 bytes without control characters
            value: any value, turned into text
        Permission: storage
        Example:
            mod.storage["greeting"] = "hi"
            assert mod.storage.get("greeting") == "hi"
        """
        ...
    def __delitem__(self, key: str) -> None:
        """Removes a value with `del mod.storage[key]`.

        Args:
            key: a key of 1 to 128 bytes without control characters
        Returns:
            Nothing. A missing key raises `KeyError`.
        Permission: storage
        Example:
            mod.storage["a"] = 1
            del mod.storage["a"]
            assert mod.storage.get("a") is None
        """
        ...
    def __contains__(self, key: str) -> bool:
        """Says whether there is a value with `key in mod.storage`.

        Args:
            key: a key of 1 to 128 bytes without control characters
        Returns:
            `True` or `False`.
        Permission: storage
        Example:
            mod.storage["a"] = 1
            assert "a" in mod.storage
            assert "b" not in mod.storage
        AMXX: vaultdata_exists
        """
        ...
    def __len__(self) -> int:
        """Counts the values with `len(mod.storage)`.

        Returns:
            The number of keys.
        Permission: storage
        Example:
            mod.storage["a"] = 1
            assert len(mod.storage) == 1
        """
        ...


class Leaderboard:
    """Keeps sorted score tables that all plugins share. Use it as `mod.leaderboard`.

    Permission: storage
    Note: The highest score ranks first. Equal scores are ordered by key.
    Note: Ranks start at 1.
    Note: Tables stay over restarts when the server has a data folder.
    Note: Cannot be used while the plugin is loading.
    Example:
        mod.leaderboard.upsert("kills", player.steamid, 12, player.name)
        for row in mod.leaderboard.top("kills", limit=3):
            player.chat(f"{row['rank']}. {row['payload']} {row['score']:.0f}")
    AMXX: get_stats, get_statsnum
    """

    def upsert(
        self, table: str, key: str, score: float, payload: Any = ""
    ) -> None:
        """Adds a row or replaces the row with the same key.

        Args:
            table: name of the table. All plugins share the tables
            key: name of the row, such as a SteamID
            score: a number
            payload: extra data. A text stays as it is, anything else is stored as JSON text. Empty
                by default
        Returns:
            Nothing. A `ValueError` when the tables are full.
        Permission: storage
        Note: The score is replaced, not added to.
        Note: A score that is not finite is stored as 0.
        Example:
            mod.leaderboard.upsert("ex_up", "id1", 10, {"name": "Ann"})
            mod.leaderboard.upsert("ex_up", "id1", 25, {"name": "Ann"})
            assert mod.leaderboard.rank("ex_up", "id1")["score"] == 25
        """
        ...
    def rank(self, table: str, key: str) -> Optional[dict[str, Any]]:
        """Finds the row of a key and its rank.

        Args:
            table: name of the table. All plugins share the tables
            key: name of the row, such as a SteamID
        Returns:
            A dict with `rank`, `total` (rows in the table), `key`, `score` (float) and `payload`
            (text), or `None` if there is no such row.
        Permission: storage
        Example:
            mod.leaderboard.upsert("ex_r", "a", 5)
            mod.leaderboard.upsert("ex_r", "b", 9)
            row = mod.leaderboard.rank("ex_r", "a")
            assert (row["rank"], row["total"]) == (2, 2)
        AMXX: get_user_stats
        """
        ...
    def top(
        self, table: str, offset: int = 0, limit: int = 15
    ) -> list[dict[str, Any]]:
        """Lists the best rows of a table.

        Args:
            table: name of the table. All plugins share the tables
            offset: how many of the best to skip, 0 by default
            limit: the most rows, 1..200, 15 by default
        Returns:
            A list of dicts with `rank`, `key`, `score` and `payload`, empty for a table that does
            not exist.
        Permission: storage
        Example:
            for n in range(5):
                mod.leaderboard.upsert("ex_t", f"p{n}", n)
            rows = mod.leaderboard.top("ex_t", offset=1, limit=2)
            assert [(r["rank"], r["key"]) for r in rows] == [(2, "p3"), (3, "p2")]
        AMXX: get_stats
        """
        ...
    def count(self, table: str) -> int:
        """Counts the rows of a table.

        Args:
            table: name of the table. All plugins share the tables
        Returns:
            The number of rows, 0 for a table that does not exist.
        Permission: storage
        Example:
            assert mod.leaderboard.count("ex_none") == 0
        AMXX: get_statsnum
        """
        ...
    def remove(self, table: str, key: str) -> bool:
        """Removes a row.

        Args:
            table: name of the table. All plugins share the tables
            key: name of the row, such as a SteamID
        Returns:
            `True` if it was there, else `False`.
        Permission: storage
        Example:
            mod.leaderboard.upsert("ex_del", "a", 1)
            assert mod.leaderboard.remove("ex_del", "a")
            assert not mod.leaderboard.remove("ex_del", "a")
        """
        ...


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
    """The object mod (from cs16 import mod) through which a plugin talks to the server. There is one
    for each plugin.

    Note: A call that needs a permission the plugin does not have raises PermissionError.
    Note: Many actions (messages, removing entities, sounds) are queued and carried out after the
        callback returns.
    Note: Every argument can be given by position or by its name. A wrong name raises TypeError.
    Example:
        @mod.info(id="ex_mod", name="Examples", version="1.0.0", permissions=[
            "entities", "messages", "menus", "timers", "commands", "cvars",
            "traces", "sound", "rpc", "weapons", "vfx", "storage"])
        def info():
            pass
    """

    vfx: Vfx
    """Holds the visual effects object, the same as vfx from cs16. It cannot be set.

    Note: Its calls need the permission vfx.
    Example:
        mod.vfx.explosion(p.origin)
    """
    storage: Storage
    """Holds the key and value store of this plugin, which is kept over map changes and reloads. It
    cannot be set.

    Note: Its calls need the permission storage.
    Example:
        mod.storage.set("greeting", "hi")
    AMXX: nvault_get, nvault_set, get_vaultdata, set_vaultdata
    """
    leaderboard: Leaderboard
    """Holds the sorted score tables of the server, shared by all plugins. It cannot be set.

    Example:
        mod.leaderboard.upsert("kills", p.steamid, p.frags)
    AMXX: get_stats
    """
    id: str
    """Holds the id of the plugin: the id given to mod.info, otherwise from the file or folder name. It
    cannot be set.

    Example:
        mod.log("plugin", mod.id, "started")
    """
    time: float
    """Holds the server time in seconds. It cannot be set.

    Example:
        player.chat("Server time: %d seconds" % mod.time)
    AMXX: get_gametime
    """
    frametime: float
    """Holds the length of the current server frame in seconds. It cannot be set.

    Note: Read it in a per-frame hook. Outside of a frame it can be 0.
    Example:
        @mod.hook("player_pre_think")
        def count_air_time(ev):
            slot = ev.player.slot
            if not ev.player.on_ground:
                airtime[slot] = airtime.get(slot, 0.0) + mod.frametime
    """
    max_clients: int
    """Holds the number of player slots of the server. It cannot be set.

    Example:
        free = mod.max_clients - len(mod.players())
    AMXX: get_maxplayers
    """
    map_name: str
    """Holds the name of the map. It cannot be set.

    Example:
        if mod.map_name.startswith("de_"):
            mod.chat_all("Bomb map")
    AMXX: get_mapname
    """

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
    ) -> Callable[[_F], _F]:
        """Says what the plugin is and which permissions it needs. Used as a decorator or called at the
        top of the file.

        Args:
            id: short unique name, default from the file name
            name: name for people
            version: version text
            author: who wrote it
            description: what it does
            permissions: list of permission names, for example "entities", "messages", or
                "http:example.com"
            fuel_per_frame: how much work the plugin may do in one call, at least 1000
        Returns:
            A decorator that leaves the function as it is.
        Note: A single file without permissions gets messages, commands, menus, timers, sound and
            vfx.
        Note: A list replaces that set, it does not add to it. Name every permission you need.
        Note: In a plugin with a mod.toml that lists permissions, those count and this list is
            ignored.
        Note: A permission name that does not exist raises ValueError, which names the right ones. A
            wrong argument name raises TypeError.
        Example:
            @mod.info(id="ex_mod", name="Examples", version="1.0.0", permissions=[
                "entities", "messages", "menus", "timers", "commands", "cvars",
                "traces", "sound", "rpc", "weapons", "vfx", "storage"])
            def info():
                pass
        AMXX: register_plugin
        """
        ...

    def hook(
        self,
        hook: Union[str, int],
        phase: Optional[Union[str, int]] = None,
        priority: int = 0,
        *,
        post: Optional[bool] = None,
        only: Union[str, Sequence[str], None] = None,
    ) -> Callable[[_F], _F]:
        """Makes a function run when something happens in the game. It gets one Event.

        Args:
            hook: name such as "player_spawn" or a HookId number
            phase: "pre", "post" or a HookPhase, the default depends on the hook, see HookPhase
            priority: lower numbers run first, default 0
            post: True or False, another way to give the phase. Keyword only
            only: names the hook is for: message names for user_message, entity classes for think,
                touch, entity_use, entity_sound, set_model, spawn_entity, map_key_values and
                add_to_full_pack, part of the line for log_event, default all
        Returns:
            A decorator that leaves the function as it is.
        Note: What the function returns is a HookAction. Nothing means CONTINUE.
        Note: Between plugins, the priority of the last hook a plugin declares for one name and
            phase counts for all of them.
        Note: ValueError for an unknown hook name, for a phase the hook does not have and for a path
            in only of entity_sound, which takes entity classes. TypeError for only on another hook.
        Example:
            @mod.hook("player_spawn")
            def spawned(ev):
                ev.player.chat("Good luck")
        AMXX: register_forward, RegisterHam, register_event, register_logevent
        """
        ...

    def chat_command(
        self,
        *commands: Union[str, Sequence[str]],
        suppress: bool = True,
        flags: "builtins.int" = 0,
        description: str = "",
    ) -> Callable[[_F], _F]:
        """Makes a function run when a player writes a command in the chat, in public or team chat.

        Args:
            commands: one or more first words, or a list of them, such as "/shop". Compared without
                case. No "/" is added
            suppress: True (default) hides the line when the function returns nothing
            flags: ADMIN_* numbers. The player needs one of them, default 0 lets everybody
            description: short text about the command
        Returns:
            A decorator. The function gets (player, args, line): args is the rest of the line as one
            text, line is all of it. It may take fewer parameters.
        Note: Return nothing to follow suppress. SUPERCEDE always hides the line. Any other value,
            also CONTINUE (0) or True, shows it even with suppress=True.
        Note: A player without the flags is told that they have no access.
        Note: The command "/shop" does not match "/shopping".
        Example:
            @mod.chat_command("/hp", "!hp")
            def hp(player, args):
                player.chat("Health: %d" % player.health)
        AMXX: register_clcmd
        """
        ...

    def console_command(
        self,
        *commands: Union[str, Sequence[str]],
        flags: "builtins.int" = 0,
        description: str = "",
    ) -> Callable[[_F], _F]:
        """Makes a command for the server console and the players' consoles.

        Args:
            commands: one or more command names, or a list of them. Compared without case
            flags: ADMIN_* numbers. A player needs one of them. The server console may always
            description: short text about the command
        Returns:
            A decorator. The function gets (player, args): player is None for the server console,
            args is the list of words after the command.
        Note: A text the function returns is printed for who typed the command.
        Note: Returning nothing or a text means HANDLED: the game does not get the command, and the
            post hook of server_command does not run. The post hook of client_command still runs.
        Note: Returning CONTINUE passes the command on to the game. SUPERCEDE also keeps the pre
            hooks of client_command and server_command from hearing it.
        Example:
            @mod.console_command("ex_add")
            def ex_add(player, args):
                return "sum: %d" % sum(int(a) for a in args)
        AMXX: register_concmd, register_clcmd, register_srvcmd
        """
        ...

    def timer(
        self, interval: float, repeat: bool = True, arg: int = 0
    ) -> Callable[[_F], _F]:
        """Makes a function run after some seconds, again and again unless repeat is False.

        Args:
            interval: seconds, at least 0.001
            repeat: True (default) to run again and again
            arg: number passed to the function, default 0
        Returns:
            A decorator. The function may take arg as its one parameter.
        Permission: timers
        Note: The decorator gives no timer id. Use mod.set_timer if you want to cancel it.
        Example:
            @mod.timer(1.0)
            def remind(arg):
                mod.chat_all("Type /hp to see your health")
        AMXX: set_task
        """
        ...

    def export_fn(
        self, name: str, callback: Optional[Callable[..., Any]] = None
    ) -> Callable[[_F], _F]:
        """Gives a function a name under which other plugins can call it with mod.call_fn.

        Args:
            name: public name. A later export of the same name replaces the earlier one
            callback: the function. Leave out to use it as a decorator
        Returns:
            The function, unchanged.
        Permission: rpc
        Note: The arguments arrive converted: a Player or Entity as its index, a position as three
            numbers, True as 1, None as 0, lists and other values as text.
        Note: If the first argument is not a number, a 0 is put in front of the others. call_fn("f",
            "Ann") arrives as f(0, "Ann").
        Note: Return a whole number or a text. A float is cut to a whole number and None becomes 0.
        Note: Without the permission rpc it raises PermissionError.
        Example:
            @mod.export_fn("vip_bonus")
            def vip_bonus(money, name=""):
                return money * 2
        AMXX: register_native, CreateMultiForward
        """
        ...

    def on_event(
        self, event_name: str, callback: Optional[Callable[..., Any]] = None
    ) -> Callable[[_F], _F]:
        """Makes a function run when a plugin sends an event with mod.emit_event.

        Args:
            event_name: name of the event
            callback: function (payload, event_name), both texts. Leave out to use it as a decorator
        Returns:
            The function, unchanged.
        Permission: rpc
        Note: Without the permission rpc it raises PermissionError.
        Example:
            def on_purchase(payload, name):
                mod.log(name, "sent", payload)

            mod.on_event("ex_hello", on_purchase)
        AMXX: CreateOneForward
        """
        ...

    def players(
        self, *, alive_only: bool = False, team: Optional[Union[str, int]] = None
    ) -> list[Player]:
        """Lists the players who are in the game, bots included.

        Args:
            alive_only: True lists only living players
            team: Team.T, Team.CT or Team.SPECTATOR, or "t", "ct", "spec", default all
        Returns:
            A list of Player.
        Note: A wrong argument name, such as alive=True, raises TypeError.
        Example:
            for player in mod.players(alive_only=True, team=Team.CT):
                player.chat("Defend the site")
        AMXX: get_players
        """
        ...
    def all_players(
        self, *, alive_only: bool = False, team: Optional[Union[str, int]] = None
    ) -> list[Player]:
        """Lists all players with a slot, also those who are still connecting.

        Args:
            alive_only: True lists only living players
            team: Team.T, Team.CT or Team.SPECTATOR, or "t", "ct", "spec", default all
        Returns:
            A list of Player.
        Example:
            everyone = mod.all_players()
        AMXX: get_players
        """
        ...
    def player(self, slot: int) -> Optional[Player]:
        """Gives the player in a slot.

        Args:
            slot: 0 to 31, as Player.slot
        Returns:
            The Player, or None when the slot is empty.
        Note: The slot is the AMX Mod X player id minus 1.
        Example:
            player = mod.player(0)
            if player:
                player.chat("You have slot 0")
        """
        ...
    def entity(self, index: int) -> Optional[Entity]:
        """Gives the entity with an index.

        Args:
            index: 0 is the world, 1 to max_clients are the players
        Returns:
            The Entity, or None when there is none.
        Example:
            body = mod.entity(1)
            if body:
                mod.log(body.classname, body.origin)
        AMXX: is_valid_ent
        """
        ...
    def entities(self, classname: Optional[str] = None) -> list[Entity]:
        """Lists the entities of the map, or those of one class.

        Args:
            classname: exact class name such as "weaponbox", default all
        Returns:
            A list of Entity.
        Example:
            spawns = mod.entities("info_player_start")
            mod.log("CT spawns:", len(spawns))
        AMXX: find_ent_by_class, cs_find_ent_by_class
        """
        ...
    def remove_entity(self, index: int) -> None:
        """Removes an entity from the game.

        Args:
            index: entity index, Entity.index
        Permission: entities
        Note: It happens after the callback returns. A plugin can stop it in the hook
            eng_remove_entity.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.remove_entity(box.index)
        AMXX: remove_entity
        """
        ...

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
        items: Optional[Sequence[Union[str, Tuple[str, str], Tuple[str, str, bool]]]] = None,
    ) -> Menu:
        """Makes a Menu. The same as Menu(...).

        Args:
            title: text above the lines
            callback: function that gets the choice, see Menu
            per_page: numbered lines per page, 0 to 7, default 7
            allow_exit: whether there is 0. Exit, default True
            back_label: text of key 8
            next_label: text of key 9
            exit_label: text of key 0
            number_color: Color.MENU code of the key numbers
            items: lines to start with: a text, `(text, info)` or `(text, info, enabled)` each
        Returns:
            The Menu. show sends it (permission menus).
        Example:
            def picked(p, item, info):
                if item >= 0:
                    p.chat("Picked " + info)
            menu = mod.menu("Color", picked)
            menu.add_item("Red").add_item("Blue").show(player)
        AMXX: menu_create
        """
        ...

    def chat_all(self, text: str) -> None:
        """Writes a line into the chat of every player.

        Args:
            text: the line, may hold Color chat codes. Cut after 190 bytes
        Permission: messages
        Note: Bots are left out.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.chat_all(Color.GREEN + "[Server] " + Color.DEFAULT + "Map vote soon")
        AMXX: client_print_color, client_print
        """
        ...
    def print_all(self, text: str) -> None:
        """Writes a line into the console of every player.

        Args:
            text: the line
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.print_all("Server restarts at 04:00")
        AMXX: client_print
        """
        ...
    def center_print(
        self, text: str, slot: Optional[Union[Player, int]] = None
    ) -> None:
        """Shows a text in the middle of the screen.

        Args:
            text: the text
            slot: a Player or slot number, default None is everybody
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Note: A slot that is neither a Player nor a number raises TypeError.
        Example:
            mod.center_print("Go!")
            mod.center_print("Only you", player)
        AMXX: client_print
        """
        ...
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
    ) -> None:
        """Shows a HUD message on the screen.

        Args:
            text: the text, cut after 511 bytes with a warning in the log
            x: 0 to 1 from the left, -1 (default) centers
            y: 0 to 1 from the top, -1 centers, default 0.35
            slot: a Player or slot number, keyword only, default None is everybody. Anything else
                raises TypeError
            channel: 1 to 4, default 1. A new text replaces the old one on the same channel
            rgba: color as (r, g, b, a) or 0xRRGGBBAA, default white
            rgba2: second color of the effects, default rgba
            effect: 0 fade in and out, 1 flicker, 2 typed letter by letter
            fadein: seconds, with effect 2 for each letter, default 0.1
            hold: seconds it stays, default 2
            fadeout: seconds, default 0.2
            fxtime: seconds of the highlight of effect 2
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.hud("Round 1", y=0.2, rgba=(0, 255, 0, 255), hold=3, channel=2)
            mod.hud("Only Ann", slot=player)
        AMXX: set_hudmessage, show_hudmessage
        """
        ...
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
    ) -> None:
        """Shows a large HUD message (director message).

        Args:
            text: the text, cut after 127 bytes with a warning in the log
            x: 0 to 1, -1 (default) centers
            y: 0 to 1, -1 centers, default 0.25
            slot: a Player or slot number, keyword only, default None is everybody. Anything else
                raises TypeError
            rgb: color as (r, g, b) or 0xRRGGBB, default white
            effect: 0 fade, 1 flicker, 2 typed
            fadein: seconds, default 0.1
            hold: seconds, default 2
            fadeout: seconds, default 0.2
            fxtime: seconds, for effect 2
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.dhud("HEADSHOT", y=0.3, rgb=(255, 0, 0), slot=player)
        AMXX: set_dhudmessage, show_dhudmessage
        """
        ...
    def screen_fade(
        self,
        duration: float = 0.5,
        hold: float = 0.1,
        flags: int = 0,
        rgba: Rgba = (0, 0, 0, 128),
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Colors the screen of players and fades it.

        Args:
            duration: seconds of the fade, default 0.5, at most about 16
            hold: seconds the color stays, default 0.1, at most about 16
            flags: 0 fades from the color to clear, 1 fades into the color, 2 multiplies with the
                picture, 4 stays until another fade. Add them up
            rgba: (r, g, b, a) or 0xRRGGBBAA, default (0, 0, 0, 128)
            slot: a Player or slot number, keyword only, default None is everybody. Anything else
                raises TypeError
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.screen_fade(1.0, 0.5, 0, (255, 0, 0, 100), slot=player)
        AMXX: message_begin
        """
        ...
    def screen_shake(
        self,
        amplitude: float = 4.0,
        duration: float = 1.0,
        frequency: float = 32.0,
        *,
        slot: Optional[Union[Player, int]] = None,
    ) -> None:
        """Shakes the screen of players.

        Args:
            amplitude: how far it shakes, default 4, at most 16
            duration: seconds, default 1, at most 16
            frequency: how fast it shakes, default 32, at most 256
            slot: a Player or slot number, keyword only, default None is everybody. Anything else
                raises TypeError
        Permission: messages
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.screen_shake(amplitude=8, duration=2, frequency=40, slot=player)
        AMXX: message_begin
        """
        ...

    def tr(
        self,
        key: str,
        *args: Any,
        slot: Optional[Union[Player, int]] = None,
        **kwargs: Any,
    ) -> str:
        """Gives a translated text in a player's language.

        Args:
            key: key of the text
            args: values for {0}, {1} or %s, %d in the text
            slot: a Player or slot whose language to use, default the server's
            kwargs: values for {name} places
        Returns:
            The text. The key itself when there is no translation.
        Note: The translations of all plugins are in one table, so make keys that no other plugin
            uses.
        Example:
            player.chat(mod.tr("WELCOME", slot=player, name=player.name))
            player.chat(mod.tr("KILLS", 3, slot=player))
        AMXX: LookupLangKey
        """
        ...
    def load_lang_toml(self, src: str) -> int:
        """Adds translations from a TOML text with one section for each language, such as [en].

        Args:
            src: the text itself, not a file name
        Returns:
            How many texts were added.
        Note: Call it at the top of the file or later.
        Example:
            mod.load_lang_toml('[en]\\nWELCOME = "Welcome, {name}"\\n[de]\\nWELCOME = "Willkommen, {name}"\\n')
        AMXX: register_dictionary
        """
        ...
    def load_lang_amxx(self, src: str) -> int:
        """Adds translations from a text in the AMX Mod X dictionary format.

        Args:
            src: the text itself, not a file name
        Returns:
            How many texts were added.
        Note: Call it at the top of the file or later.
        Example:
            mod.load_lang_amxx("[en]\\nKILLS = You have %d kills\\n")
        AMXX: register_dictionary
        """
        ...

    def cvar(self, name: str, default: str = "") -> str:
        """Reads a console variable as text.

        Args:
            name: name of the cvar
            default: text to give when there is none, default ""
        Returns:
            The value as text.
        Example:
            if mod.cvar("sv_password"):
                mod.chat_all("This server has a password")
            mode = mod.cvar("my_mode", "normal")
        AMXX: get_cvar_string, get_pcvar_string
        """
        ...
    def server_info(self, key: str) -> Optional[str]:
        """Reads a key of serverinfo, which everybody can ask the server for.

        Args:
            key: the key
        Returns:
            The value, or None.
        Permission: cvars
        Example:
            website = mod.server_info("website")
            if website is None:
                mod.log("no website is set")
        """
    def set_server_info(self, key: str, value: str) -> None:
        """Sets a key of serverinfo. A cvar of the same name changes too.

        Args:
            key: the key
            value: the value, "" takes the key out
        Permission: cvars
        Note: Keys that start with * and password keys are refused with ValueError.
        Note: serverinfo has room for 512 bytes.
        Example:
            mod.set_server_info("discord", "no")
        AMXX: FM_SetKeyValue
        """
    def local_info(self, key: str) -> Optional[str]:
        """Reads a key of localinfo, which only the server and its plugins see.

        Args:
            key: the key
        Returns:
            The value, or None.
        Permission: cvars
        Example:
            winner = mod.local_info("last_winner")
            if winner:
                mod.chat_all("Last winner: " + winner)
        AMXX: get_localinfo
        """
    def set_local_info(self, key: str, value: str) -> None:
        """Sets a key of localinfo. It stays over map changes.

        Args:
            key: the key
            value: the value, "" takes the key out
        Permission: cvars
        Example:
            mod.set_local_info("last_winner", "Ann")
        AMXX: set_localinfo
        """
        ...
    def is_map_valid(self, name: str) -> bool:
        """Says whether the server has a map.

        Args:
            name: map name without .bsp
        Returns:
            True or False.
        Permission: cvars
        Example:
            if not mod.is_map_valid("de_nothing"):
                mod.log("no such map")
        AMXX: is_map_valid
        """
    def is_dedicated_server(self) -> bool:
        """Says whether this is a dedicated server.

        Returns:
            False in a game that a player hosts in their own client.
        Example:
            mod.log("dedicated:", mod.is_dedicated_server())
        AMXX: is_dedicated_server
        """
    def game_name(self) -> str:
        """Gives the game name that the server list shows.

        Returns:
            The name.
        Example:
            mod.log("game name:", mod.game_name())
        AMXX: FM_GetGameDescription
        """
    def set_game_name(self, name: Optional[str] = None) -> None:
        """Changes the game name that the server list shows, until the plugin is unloaded.

        Args:
            name: at most 63 bytes on one line. None (default) or "" takes your name back
        Permission: cvars
        Note: With several plugins the one that set it last counts.
        Example:
            mod.set_game_name("Zombie Escape")
        AMXX: FM_GetGameDescription
        """
    def on_pause(self, func: _F) -> _F:
        """Makes a function run before this plugin is paused (mod_pause or web admin).

        Args:
            func: function without arguments
        Returns:
            The function, unchanged.
        Permission: timers
        Note: At most 16 functions for on_pause and on_unpause together.
        Example:
            @mod.on_pause
            def put_away():
                mod.set_local_info("shop", "closed")
        AMXX: plugin_pause
        """
    def on_unpause(self, func: _F) -> _F:
        """Makes a function run when this plugin goes on after a pause.

        Args:
            func: function without arguments
        Returns:
            The function, unchanged.
        Permission: timers
        Note: At most 16 functions for on_pause and on_unpause together.
        Example:
            @mod.on_unpause
            def bring_back():
                mod.set_local_info("shop", "open")
        AMXX: plugin_unpause
        """
    def cvar_float(self, name: str, default: float = 0.0) -> float:
        """Reads a console variable as a number with decimals.

        Args:
            name: name of the cvar
            default: given when there is no such cvar or it is not a number, default 0.0
        Returns:
            A float.
        Example:
            minutes = mod.cvar_float("mp_roundtime", 5.0)
        AMXX: get_cvar_float, get_pcvar_float
        """
        ...
    def cvar_int(self, name: str, default: int = 0) -> int:
        """Reads a console variable as a whole number.

        Args:
            name: name of the cvar
            default: given when there is no such cvar or it is not a whole number, default 0
        Returns:
            An int.
        Note: A value such as "1.5" or "800.0" is not a whole number and gives the default.
        Example:
            if mod.cvar_int("sv_gravity", 800) < 800:
                mod.chat_all("Low gravity is on")
        AMXX: get_cvar_num, get_pcvar_num
        """
        ...
    def set_cvar(self, name: str, value: Any) -> None:
        """Changes a console variable.

        Args:
            name: name of the cvar
            value: new value. It is turned into text
        Permission: cvars
        Note: Password cvars that the plugin did not make cannot be set. A warning is logged.
        Note: True is stored as "1" and False as "0".
        Example:
            mod.set_cvar("sv_gravity", 600)
        AMXX: set_cvar_string, set_cvar_num, set_cvar_float, set_pcvar_num
        """
        ...

    def set_timer(
        self,
        delay_sec: float,
        callback: Callable[..., Any],
        repeat: bool = False,
        arg: int = 0,
    ) -> int:
        """Runs a function after some seconds.

        Args:
            delay_sec: seconds, at least 0.001
            callback: function. It may take arg as its one parameter
            repeat: True runs it again and again, default False
            arg: number passed to the function, default 0
        Returns:
            The timer id for cancel_timer.
        Permission: timers
        Example:
            def announce(number):
                mod.chat_all("Announcement %d" % number)

            once = mod.set_timer(0.5, announce, arg=1)
            again = mod.set_timer(0.5, announce, repeat=True, arg=2)
        AMXX: set_task
        """
        ...
    def cancel_timer(self, timer_id: int) -> None:
        """Stops a timer made by set_timer.

        Args:
            timer_id: id that set_timer returned
        Permission: timers
        Note: An id of a timer that is over is ignored. 0 or a negative number raises ValueError.
        Example:
            mod.cancel_timer(again)
        AMXX: remove_task
        """
        ...

    def register_custom_weapon(self, spec: CustomWeapon) -> None:
        """Adds a weapon of your own that is made from one of the game.

        Args:
            spec: a CustomWeapon
        Permission: weapons
        Note: Call it while the plugin file is loading.
        Note: Give it with player.give_custom_weapon(id).
        Note: The permission entities is enough too while the server runs.
        Example:
            mod.register_custom_weapon(CustomWeapon("thunder", WeaponId.DEAGLE, "Thunder", damage=1.6))
        """
        ...
    def call_fn(self, name: str, *args: Any) -> Any:
        """Calls a function that a plugin exported, your own too.

        Args:
            name: name of the export
            args: values for the function, see Mod.export_fn for how they arrive
        Returns:
            The whole number or text the function gave (0 when it gave nothing). None when nobody
            has that name.
        Permission: rpc
        Example:
            price = mod.call_fn("vip_bonus", 300, "Ann")
            if price is not None:
                mod.log("price with bonus:", price)
        AMXX: callfunc_begin, ExecuteForward
        """
        ...
    def emit_event(self, event_name: str, payload: Any = "") -> None:
        """Sends an event to every plugin that listens with mod.on_event, your own too.

        Args:
            event_name: name of the event
            payload: a text, or a value that can be written as JSON, default ""
        Permission: rpc
        Note: It arrives after your callback has returned.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.emit_event("ex_hello", {"from": "shop"})
        AMXX: ExecuteForward
        """
        ...
    def http_post_json(
        self,
        url: str,
        body: Union[str, dict[str, Any], list[Any]],
        callback: Optional[Callable[[int, str, Optional[str]], Any]] = None,
    ) -> bool:
        """Sends an HTTP POST with JSON to a web server, without waiting for it.

        Args:
            url: http or https address of a host named in the permissions
            body: a text, dict or list, at most 64 KiB
            callback: function (status, body, error) for the answer. Error is None when there was
                none, default None
        Returns:
            True when the request was accepted.
        Permission: http:<host>
        Note: ValueError for a bad address or a body that is too large, PermissionError for a host
            that is not allowed.
        Example:
            def done(status, body, error):
                mod.log("answer", status, error)

            mod.http_post_json("https://example.com/hook", {"winner": "CT"}, done)
        """
        ...

    def precache_sound(self, sample: str) -> None:
        """Loads a sound of your own so that players get it and it can be played.

        Args:
            sample: path below the sound folder, such as "misc/bonus.wav"
        Permission: sound
        Note: Call it while the plugin file is loading, so it is there when players join.
        Note: After the map has started a file that is not there yet raises RuntimeError: the
            players cannot get it any more.
        Example:
            mod.precache_sound("misc/bonus.wav")
        AMXX: precache_sound
        """
        ...
    def emit_sound(
        self,
        ent_index: Union[Player, Entity, int],
        sample: str,
        channel: int = 0,
        volume: float = 1.0,
        attenuation: float = 0.8,
        pitch: int = 100,
    ) -> None:
        """Plays a sound from a player or an entity.

        Args:
            ent_index: a Player, an Entity or an entity index
            sample: path below the sound folder
            channel: 0 to 255, default 0. The game uses 0 to 7, a new sound ends the one before on
                the same channel except on 0
            volume: 0 to 1, default 1
            attenuation: 0 heard everywhere to 4 only close by, default 0.8
            pitch: 1 to 255, 100 is normal
        Permission: sound
        Note: Values out of range are limited to the range.
        Note: Other plugins can stop it in the hook eng_emit_sound.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Note: A sound that is not precached raises ValueError.
        Example:
            mod.emit_sound(player, "misc/bonus.wav", volume=0.8, pitch=120)
        AMXX: emit_sound
        """
        ...
    def change_level(self, map_name: str) -> None:
        """Changes the map.

        Args:
            map_name: map name without .bsp
        Permission: commands
        Note: It happens after the callback returns. A plugin can stop it in eng_change_level.
        Note: A map the server does not have gives no error. Check with is_map_valid.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Example:
            mod.change_level("other_room")
        AMXX: server_changelevel, engine_changelevel
        """
        ...
    def server_exec(self, line: str) -> None:
        """Runs console lines on the server.

        Args:
            line: one line. Several commands can be split with ;
        Permission: commands
        Note: Only these work: setting a cvar, changelevel and map, kick, banid, removeid, addip,
            removeip, exec, say, echo, mod_pause, mod_unpause, mod_unload, and commands that plugins
            made.
        Note: It happens after the callback returns.
        Note: Raises RuntimeError when called while the plugin file is loading.
        Note: Other server commands, such as bot_add or status, do nothing. A line in the console
            says that the command is unknown.
        Example:
            mod.server_exec("sv_gravity 500; say Low gravity now")
        AMXX: server_cmd, server_exec
        """
        ...
    def end_round(self, winner: Optional[Union[str, int]] = None, text: Optional[str] = None) -> bool:
        """Ends the round now.

        Args:
            winner: Team.T, Team.CT, "t" or "ct". None or 0 is a draw
            text: text in the middle of everybody's screen
        Returns:
            True if the round ended. False when it is over already, a GameMode runs, or it cannot be
            ended.
        Permission: entities
        Note: Another winner raises ValueError.
        Note: While a GameMode runs use its win.
        Example:
            if mod.end_round(Team.CT, "Time is up, CTs win"):
                mod.log("round ended")
        AMXX: rg_round_end
        """
        ...
    def trace_fraction(self, start: Vec3, end: Vec3) -> float:
        """Tells how far a straight line gets before it meets the world.

        Args:
            start: position (x, y, z)
            end: position (x, y, z)
        Returns:
            0 to 1, the part of the way that is free. 1.0 when nothing is in the way.
        Permission: traces
        Note: Only the walls of the map are checked, not players or entities. Use trace_line for
            those.
        Example:
            start = player.origin
            ahead = (start[0] + 4000, start[1], start[2])
            if mod.trace_fraction(start, ahead) < 1.0:
                mod.log("a wall is in the way")
        AMXX: trace_line
        """
        ...
    def stand_spot(self, point: Vec3, max_drop: float = 64.0) -> Optional[Vec3]:
        """Finds where a standing player would land when dropped from a point.

        Args:
            point: position (x, y, z)
            max_drop: how far down to look, in map units, default 64
        Returns:
            The player origin (36 units above the floor). None when they do not fit there (in a
            wall, water, sky or trigger_hurt) or the floor is too far.
        Permission: traces
        Note: Without collision data the point itself is given.
        Example:
            spot = mod.stand_spot((200, 200, 500), max_drop=1000)
            if spot:
                player.origin = spot
        """
        ...
    def walk_area(
        self, mins: Vec3, maxs: Vec3, max_distance: float, spacing: float = 0
    ) -> list[dict[str, Any]]:
        """Lists places a standing player can walk to from inside a box.

        Args:
            mins: lowest corner (x, y, z) of the box
            maxs: highest corner
            max_distance: how far from the box to look, in map units
            spacing: only places at least this far apart, default 0 gives places 32 units apart
        Returns:
            A list of dicts {"origin", "distance", "parent"}, nearest first. parent is the list
            index of the place it was reached from, -1 for a start.
        Permission: traces
        Note: At most 6144 places are given.
        Example:
            spots = mod.walk_area((0, 0, 0), (64, 64, 72), 2000, spacing=256)
            far = spots[-1]["origin"]
        """
        ...
    def log(self, *args: Any) -> None:
        """Writes a line to the server log with the plugin's name.

        Args:
            args: values, joined with spaces
        Note: At most 128 lines in one callback, the rest is dropped.
        Example:
            mod.log("spots found:", len(spots))
        AMXX: log_amx, server_print
        """
        ...


mod: Mod
vfx: Vfx
