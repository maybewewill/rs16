//! What goes into a live call and comes out of it: calls of a plugin that the server answers in the
//! middle of a callback.

/// Longest text and list, and how deep lists go.
const MAX_TEXT: usize = 4096;
const MAX_LIST: usize = 4096;
const MAX_DEPTH: usize = 4;

/// What goes into a live call and comes out of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LiveValue {
    #[default]
    None,
    Int(i64),
    Float(f32),
    Text(String),
    Vec3([f32; 3]),
    List(Vec<LiveValue>),
    /// The handle of an entity, its index and a number that no other entity had there.
    Entity(i64),
}

impl LiveValue {
    /// One tag byte, then the value, little endian: 0 nothing, 1 `i64`, 2 `f32`, 3 text (`u32`
    /// length, UTF-8), 4 three `f32`, 5 list (`u32` count, values), 6 entity (`i64`).
    pub fn encode(&self, out: &mut Vec<u8>) {
        // In one go: the interpreter of the plugins pays for each step.
        fn put<const N: usize>(out: &mut Vec<u8>, tag: u8, value: [u8; N]) {
            out.push(tag);
            out.extend_from_slice(&value);
        }
        match self {
            Self::None => out.push(0),
            Self::Int(x) => put(out, 1, x.to_le_bytes()),
            Self::Float(x) => put(out, 2, x.to_le_bytes()),
            Self::Text(text) => {
                put(out, 3, (text.len() as u32).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            Self::Vec3([x, y, z]) => {
                let [[a, b, c, d], [e, f, g, h], [i, j, k, l]] = [x, y, z].map(|x| x.to_le_bytes());
                put(out, 4, [a, b, c, d, e, f, g, h, i, j, k, l]);
            }
            Self::List(list) => {
                Self::encode_list(list.len(), out);
                list.iter().for_each(|x| x.encode(out));
            }
            Self::Entity(x) => put(out, 6, x.to_le_bytes()),
        }
    }

    /// The start of a list, whose `len` values follow.
    pub fn encode_list(len: usize, out: &mut Vec<u8>) {
        out.push(5);
        out.extend_from_slice(&(len as u32).to_le_bytes());
    }

    /// The values one after another in `bytes`; `None` when they are no values.
    pub fn decode_all(mut bytes: &[u8]) -> Option<Vec<Self>> {
        let mut all = Vec::new();
        while !bytes.is_empty() {
            if all.len() == MAX_LIST {
                return None;
            }
            all.push(Self::decode(&mut bytes)?);
        }
        Some(all)
    }

    /// The next value in `bytes`.
    pub fn decode(bytes: &mut &[u8]) -> Option<Self> {
        Self::decode_in(bytes, 0)
    }

    /// The length of the list that is next in `bytes`; its values follow.
    pub fn decode_list(bytes: &mut &[u8]) -> Option<usize> {
        let (head, rest) = bytes.split_first_chunk::<5>()?;
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        // A value has one byte or more.
        let ok = head[0] == 5 && len <= MAX_LIST.min(rest.len());
        ok.then(|| *bytes = rest)?;
        Some(len)
    }

    fn decode_in(bytes: &mut &[u8], depth: usize) -> Option<Self> {
        fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
            let (head, rest) = bytes.split_first_chunk()?;
            *bytes = rest;
            Some(*head)
        }
        let float = |bytes: &mut &[u8]| take(bytes).map(f32::from_le_bytes);
        if bytes.first() == Some(&5) && depth < MAX_DEPTH {
            let len = Self::decode_list(bytes)?;
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(Self::decode_in(bytes, depth + 1)?);
            }
            return Some(Self::List(values));
        }
        let [tag] = take(bytes)?;
        Some(match tag {
            0 => Self::None,
            1 => Self::Int(i64::from_le_bytes(take(bytes)?)),
            2 => Self::Float(float(bytes)?),
            3 => {
                let len = u32::from_le_bytes(take(bytes)?) as usize;
                let len = Some(len).filter(|len| *len <= MAX_TEXT)?;
                let (text, rest) = bytes.split_at_checked(len)?;
                *bytes = rest;
                Self::Text(String::from_utf8(text.to_vec()).ok()?)
            }
            4 => Self::Vec3([float(bytes)?, float(bytes)?, float(bytes)?]),
            6 => Self::Entity(i64::from_le_bytes(take(bytes)?)),
            _ => return None,
        })
    }
}

macro_rules! from {
    ($($kind:ty => $value:expr),* $(,)?) => {
        $(impl From<$kind> for LiveValue {
            fn from(x: $kind) -> Self {
                $value(x)
            }
        })*
    };
}

from! {
    bool => |x| Self::Int(i64::from(x)),
    u8 => |x| Self::Int(i64::from(x)),
    i32 => |x| Self::Int(i64::from(x)),
    u32 => |x| Self::Int(i64::from(x)),
    i64 => Self::Int,
    f32 => Self::Float,
    &str => |x| Self::Text(String::from(x)),
    String => Self::Text,
    [f32; 3] => Self::Vec3,
    Vec<LiveValue> => Self::List,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_as_they_went() {
        let all = vec![
            LiveValue::None,
            LiveValue::Int(-3 << 40),
            LiveValue::Float(0.25),
            LiveValue::Entity(7 << 16 | 40),
            LiveValue::Text("žluť".to_string()),
            LiveValue::Vec3([1.0, -2.5, 4096.0]),
            LiveValue::List(vec![LiveValue::Int(1), LiveValue::List(vec![])]),
        ];
        let mut bytes = Vec::new();
        all.iter().for_each(|x| x.encode(&mut bytes));
        assert_eq!(LiveValue::decode_all(&bytes).as_ref(), Some(&all));
        for cut in 1..bytes.len() {
            // A cut in between two values is a shorter list, never a wrong one.
            if let Some(short) = LiveValue::decode_all(&bytes[..cut]) {
                assert_eq!(short, all[..short.len()]);
            }
        }
    }

    #[test]
    fn bytes_of_a_broken_module_are_refused() {
        let list = |n: u32| [&[5u8][..], &n.to_le_bytes()].concat();
        assert_eq!(LiveValue::decode_all(&list(u32::MAX)), None);
        assert_eq!(LiveValue::decode_all(&list(1).repeat(50)), None);
        assert_eq!(LiveValue::decode_all(&[3, 2, 0, 0, 0, 0xff, 0xff]), None);
        assert_eq!(LiveValue::decode_all(&[9]), None);
    }
}
