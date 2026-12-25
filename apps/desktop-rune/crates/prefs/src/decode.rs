//! Reading settings written by another version of the app: one unreadable field costs that field.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

pub fn to_map<T: Serialize>(value: &T) -> Map<String, Value> {
    match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Fields that do not decode keep their default.
pub fn lenient<T: Default + Serialize + DeserializeOwned>(raw: &Map<String, Value>) -> T {
    if let Ok(whole) = T::deserialize(raw) {
        return whole;
    }
    let mut kept = to_map(&T::default());
    for (key, value) in raw {
        let before = kept.insert(key.clone(), value.clone());
        if T::deserialize(&kept).is_err() {
            match before {
                Some(before) => kept.insert(key.clone(), before),
                None => kept.remove(key),
            };
        }
    }
    T::deserialize(&kept).unwrap_or_default()
}

pub fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    from: D,
) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).unwrap_or_default())
}

/// Lists keep the entries that decode.
pub fn list<T: DeserializeOwned>(raw: Option<&Value>) -> Vec<T> {
    let items = raw.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    items.iter().filter_map(|item| T::deserialize(item).ok()).collect()
}
