//! Deserialization into `&'static` data.
//!
//! Effects point into the static tables (`&'static [Effect]`, `&'static str`), so reading one
//! from JSON has to produce `'static` data. Each distinct value is leaked once and reused; the
//! values come from the static tables, so the number of distinct ones is bounded.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

/// `&'static str` under another name: serde would otherwise borrow the field from the input,
/// which then has to be `'static` too. Use with `deserialize_with = "static_data::str"`.
pub type StaticStr = &'static str;
/// `&'static [u8]` under another name, for the same reason.
pub type StaticBytes = &'static [u8];
/// Labelled effect lists (`Effect::ChooseOne`).
pub type LabelledEffects = &'static [(&'static str, &'static [crate::effects::Effect])];

type Interned = HashMap<(TypeId, String), &'static (dyn Any + Send + Sync)>;
static INTERNED: LazyLock<Mutex<Interned>> = LazyLock::new(Default::default);

fn intern<T: Serialize + Send + Sync + 'static>(items: Vec<T>) -> serde_json::Result<&'static [T]> {
    let key = (TypeId::of::<T>(), serde_json::to_string(&items)?);
    let mut interned = INTERNED.lock().unwrap();
    if let Some(known) = interned.get(&key) {
        return Ok(known.downcast_ref::<Vec<T>>().expect("keyed by type"));
    }
    let leaked: &'static Vec<T> = Box::leak(Box::new(items));
    interned.insert(key, leaked);
    Ok(leaked)
}

fn intern_str(s: String) -> serde_json::Result<&'static str> {
    Ok(intern(vec![s])?[0].as_str())
}

pub fn str<'de, D: Deserializer<'de>>(d: D) -> Result<&'static str, D::Error> {
    intern_str(String::deserialize(d)?).map_err(D::Error::custom)
}

pub fn slice<'de, D, T>(d: D) -> Result<&'static [T], D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Serialize + Send + Sync + 'static,
{
    intern(Vec::<T>::deserialize(d)?).map_err(D::Error::custom)
}

/// `(id, number)` pairs (`Effect::RallyPoolSlots`).
pub fn pairs<'de, D: Deserializer<'de>>(d: D) -> Result<&'static [(&'static str, u16)], D::Error> {
    let pairs = Vec::<(String, u16)>::deserialize(d)?
        .into_iter()
        .map(|(id, n)| Ok((intern_str(id)?, n)))
        .collect::<serde_json::Result<Vec<_>>>();
    pairs.and_then(intern).map_err(D::Error::custom)
}

pub fn labelled_effects<'de, D: Deserializer<'de>>(d: D) -> Result<LabelledEffects, D::Error> {
    let options = Vec::<(String, Vec<crate::effects::Effect>)>::deserialize(d)?
        .into_iter()
        .map(|(label, effects)| Ok((intern_str(label)?, intern(effects)?)))
        .collect::<serde_json::Result<Vec<_>>>();
    options.and_then(intern).map_err(D::Error::custom)
}
