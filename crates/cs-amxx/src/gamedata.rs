//! The members of the original's game classes: where they lie, what they hold. The numbers come
//! from the data files of AMX Mod X (`gamedata.txt` beside this file).

use std::collections::HashMap;
use std::sync::OnceLock;

/// `FieldType` of `fakemeta_const.inc`, by its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    None,
    Float,
    StringInt,
    StringPtr,
    String,
    ClassPtr,
    Class,
    Structure,
    EHandle,
    EntVars,
    Edict,
    Vector,
    Pointer,
    Integer,
    Function,
    Boolean,
    Short,
    Character,
}

/// `BaseFieldType`: which natives may ask for a member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Base {
    None,
    Integer,
    Float,
    Vector,
    Entity,
    String,
}

impl Base {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Base::None => "none",
            Base::Integer => "integer",
            Base::Float => "float",
            Base::Vector => "vector",
            Base::Entity => "entity",
            Base::String => "string",
        }
    }
}

impl Kind {
    fn from_word(word: &str) -> Kind {
        match word {
            "float" => Kind::Float,
            "stringint" => Kind::StringInt,
            "stringptr" => Kind::StringPtr,
            "string" => Kind::String,
            "classptr" => Kind::ClassPtr,
            "class" => Kind::Class,
            "structure" => Kind::Structure,
            "ehandle" => Kind::EHandle,
            "entvars" => Kind::EntVars,
            "edict" => Kind::Edict,
            "vector" => Kind::Vector,
            "pointer" => Kind::Pointer,
            "integer" => Kind::Integer,
            "function" => Kind::Function,
            "boolean" => Kind::Boolean,
            "short" => Kind::Short,
            "character" => Kind::Character,
            _ => Kind::None,
        }
    }

    pub(crate) fn base(self) -> Base {
        match self {
            Kind::None => Base::None,
            Kind::Float => Base::Float,
            Kind::Vector => Base::Vector,
            Kind::ClassPtr | Kind::EntVars | Kind::Edict | Kind::EHandle => Base::Entity,
            Kind::String | Kind::StringPtr => Base::String,
            _ => Base::Integer,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Member {
    pub name: &'static str,
    /// Bytes from the start of the object, Windows build.
    pub offset: i32,
    pub kind: Kind,
    /// Elements of an array, 0 for a single value.
    pub size: i32,
    pub unsigned: bool,
}

impl Member {
    /// Bytes of one element; 0 for a class or structure, whose inside is not known.
    pub(crate) fn stride(&self) -> i32 {
        match self.kind {
            // `CUnifiedSignals`: what was raised, then the state.
            Kind::Class if self.name == "m_signals" => 8,
            Kind::None | Kind::Class | Kind::Structure => 0,
            Kind::Vector => 12,
            Kind::EHandle => 8,
            Kind::Short => 2,
            Kind::Boolean | Kind::Character | Kind::String => 1,
            _ => 4,
        }
    }
}

type Classes = HashMap<&'static str, Vec<Member>>;

fn parse(text: &'static str) -> Classes {
    let mut classes = Classes::new();
    let mut class = "";
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let Some(member) = line.strip_prefix(' ') else {
            class = line;
            continue;
        };
        let mut words = member.split(' ');
        let (Some(name), Some(Ok(offset)), Some(kind)) = (
            words.next(),
            words.next().map(str::parse),
            words.next().map(Kind::from_word),
        ) else {
            continue;
        };
        let (mut size, mut unsigned) = (0, false);
        for word in words {
            match word.parse() {
                Ok(n) => size = n,
                Err(_) => unsigned = true,
            }
        }
        classes.entry(class).or_default().push(Member {
            name,
            offset,
            kind,
            size,
            unsigned,
        });
    }
    classes
}

fn classes() -> &'static Classes {
    static CLASSES: OnceLock<Classes> = OnceLock::new();
    CLASSES.get_or_init(|| parse(include_str!("gamedata.txt")))
}

/// A member of a class itself, not of its parents, as in the original.
pub(crate) fn find(class: &str, member: &str) -> Option<&'static Member> {
    classes().get(class)?.iter().find(|m| m.name == member)
}

/// The member a byte of an object belongs to, and how far into it the byte is. `chain`: the
/// class of the object and its parents.
pub(crate) fn at(chain: &[&str], byte: i32) -> Option<(&'static Member, i32)> {
    let mut members = chain.iter().filter_map(|c| classes().get(*c)).flatten();
    members.find_map(|m| {
        let into = byte.checked_sub(m.offset)?;
        (0..m.stride() * m.size.max(1))
            .contains(&into)
            .then_some((m, into))
    })
}

pub(crate) const PLAYER: &[&str] = &[
    "CBasePlayer",
    "CBaseMonster",
    "CBaseToggle",
    "CBaseAnimating",
    "CBaseDelay",
    "CBaseEntity",
];

/// The classes of the weapon with this number, the most special one first.
pub(crate) fn weapon(id: u8) -> [&'static str; 6] {
    const OWN: [&str; 31] = [
        "",
        "CP228",
        "CWShield",
        "CSCOUT",
        "CHEGrenade",
        "CXM1014",
        "CC4",
        "CMAC10",
        "CAUG",
        "CSmokeGrenade",
        "CELITE",
        "CFiveSeven",
        "CUMP45",
        "CSG550",
        "CGalil",
        "CFamas",
        "CUSP",
        "CGLOCK18",
        "CAWP",
        "CMP5N",
        "CM249",
        "CM3",
        "CM4A1",
        "CTMP",
        "CG3SG1",
        "",
        "CDEAGLE",
        "CSG552",
        "CAK47",
        "CKnife",
        "CP90",
    ];
    [
        OWN.get(usize::from(id)).copied().unwrap_or(""),
        "CBasePlayerWeapon",
        "CBasePlayerItem",
        "CBaseAnimating",
        "CBaseDelay",
        "CBaseEntity",
    ]
}

/// The classes of an entity that is neither a player nor a carried weapon.
pub(crate) fn entity(classname: &str) -> &'static [&'static str] {
    match classname {
        "grenade" => &[
            "CGrenade",
            "CBaseMonster",
            "CBaseToggle",
            "CBaseAnimating",
            "CBaseDelay",
            "CBaseEntity",
        ],
        "hostage_entity" | "monster_scientist" => &[
            "CHostage",
            "CBaseMonster",
            "CBaseToggle",
            "CBaseAnimating",
            "CBaseDelay",
            "CBaseEntity",
        ],
        "weaponbox" => &["CWeaponBox", "CBaseEntity"],
        "armoury_entity" => &["CArmoury", "CBaseEntity"],
        _ => &["CBaseEntity"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_at(chain: &[&str], byte: i32) -> Option<(&'static str, i32)> {
        at(chain, byte).map(|(m, into)| (m.name, into))
    }

    #[test]
    fn offsets_find_members_and_their_elements() {
        // The offsets plugins use, in cells or bytes.
        assert_eq!(name_at(PLAYER, 114 * 4), Some(("m_iTeam", 0)));
        assert_eq!(name_at(PLAYER, 380 * 4), Some(("m_rgAmmo", 16)));
        assert_eq!(name_at(PLAYER, 373 * 4), Some(("m_pActiveItem", 0)));
        assert_eq!(name_at(PLAYER, 235 * 4), Some(("m_signals", 4)));
        assert_eq!(name_at(PLAYER, 193 * 4 + 1), Some(("m_bHasC4", 0)));
        assert_eq!(name_at(PLAYER, 492 * 4), Some(("m_szAnimExtention", 0)));
        assert_eq!(name_at(PLAYER, 518), None);
        assert_eq!(name_at(&weapon(28), 51 * 4), Some(("m_iClip", 0)));
        assert_eq!(name_at(&weapon(21), 324), Some(("m_flPumpTime", 0)));
        assert_eq!(name_at(&weapon(28), 9999), None);
        assert_eq!(name_at(entity("grenade"), 385), Some(("m_bIsC4", 0)));
        let hostage = name_at(entity("hostage_entity"), 1948);
        assert_eq!(hostage, Some(("m_iHostageIndex", 0)));
        assert_eq!(name_at(PLAYER, i32::MIN), None);
    }

    #[test]
    fn members_carry_type_and_size() {
        let ammo = find("CBasePlayer", "m_rgAmmo").unwrap();
        assert_eq!((ammo.kind, ammo.size), (Kind::Integer, 32));
        let damage = find("CBaseMonster", "m_rgbTimeBasedDamage").unwrap();
        assert!(damage.kind == Kind::Character && damage.unsigned);
        // Only the class that has the member itself.
        assert!(find("CBasePlayer", "m_flNextAttack").is_none());
        assert!(find("CHalfLifeMultiplay", "m_iNumCTWins").is_some());
        assert!(classes().len() > 115);
    }
}
