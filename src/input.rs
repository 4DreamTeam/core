//! JSON boundaries for hosts. Decode raw bytes before constructing a map.
//! A caller that already collapsed duplicate fields cannot recover them.
use crate::Result;
use schemars::JsonSchema;
use serde::de::{self, DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::{
    any::TypeId,
    collections::HashMap,
    fmt,
    sync::{Arc, LazyLock, RwLock},
};

/// Decode a JSON value, rejecting repeated names at every depth.
pub fn json(bytes: &[u8]) -> Result<Value> {
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let value = unique_value(&mut parser).map_err(|_| crate::Error::from_code("invalid_input"))?;
    parser
        .end()
        .map_err(|_| crate::Error::from_code("invalid_input"))?;
    Ok(value)
}
pub(crate) fn unique_value<'de, D: de::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Value, D::Error> {
    Unique.deserialize(d)
}
struct Unique;
impl<'de> DeserializeSeed<'de> for Unique {
    type Value = Value;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Unique {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, v: bool) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_str<E>(self, v: &str) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> std::result::Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = a.next_element_seed(Unique)? {
            values.push(value)
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> std::result::Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = a.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate_parameter"));
            }
            values.insert(key, a.next_value_seed(Unique)?);
        }
        Ok(Value::Object(values))
    }
}

// Serde also accepts positional structs, map-shaped unit enums and extra
// fields on tagged unit variants. Check structural alternatives against the
// generated input schema. Ranges, permissions and row errors belong to Core.
fn shape(v: &Value, s: &Value, root: &Value) -> bool {
    if let Some(reference) = s["$ref"].as_str() {
        return reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
            .is_some_and(|target| shape(v, target, root));
    }
    if let Some(excluded) = s.get("not")
        && shape(v, excluded, root)
    {
        return false;
    }
    for keyword in ["anyOf", "oneOf"] {
        if let Some(branches) = s[keyword].as_array()
            && !branches.iter().any(|b| shape(v, b, root))
        {
            return false;
        }
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        return false;
    }
    if let Some(choices) = s["enum"].as_array()
        && !choices.contains(v)
    {
        return false;
    }
    let matches = |kind: &Value| match kind.as_str() {
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        Some("string") => v.is_string(),
        Some("boolean") => v.is_boolean(),
        Some("null") => v.is_null(),
        Some("integer") => v.is_i64() || v.is_u64(),
        _ => false,
    };
    if let Some(kind) = s.get("type")
        && !kind
            .as_array()
            .map_or_else(|| matches(kind), |types| types.iter().any(matches))
    {
        return false;
    }
    if let Some(items) = v.as_array()
        && let Some(item) = s.get("items")
    {
        return items.iter().all(|v| shape(v, item, root));
    }
    if let Some(fields) = v.as_object() {
        if let Some(required) = s["required"].as_array()
            && required
                .iter()
                .any(|k| !fields.contains_key(k.as_str().unwrap()))
        {
            return false;
        }
        return fields.iter().all(|(k, v)| match s["properties"].get(k) {
            Some(field) => shape(v, field, root),
            None => s["additionalProperties"] != false,
        });
    }
    true
}

/// Decode a request using its named fields. Use with trusted, nonrecursive
/// request types from this crate and values decoded by [json].
pub fn parse<T: DeserializeOwned + JsonSchema + 'static>(v: Value) -> Result<T> {
    static SCHEMAS: LazyLock<RwLock<HashMap<TypeId, Arc<Value>>>> = LazyLock::new(Default::default);
    let id = TypeId::of::<T>();
    let cached = SCHEMAS.read().unwrap().get(&id).cloned();
    let schema = cached.unwrap_or_else(|| {
        let schema = Arc::new(serde_json::to_value(schemars::schema_for!(T)).unwrap());
        SCHEMAS.write().unwrap().insert(id, schema.clone());
        schema
    });
    ensure!(shape(&v, &schema, &schema), "invalid_input");
    serde_json::from_value(v).map_err(|_| crate::Error::from_code("invalid_input"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Activity, Archive, Edit};
    use serde_json::json;
    #[test]
    fn escaped_duplicate_in_collection() {
        assert_eq!(
            json(br#"{"a":[{"k":1,"\u006c":2},{"k":3}]}"#).unwrap(),
            json!({"a":[{"k":1,"l":2},{"k":3}]})
        );
        let err = json(br#"{"a":[{"k":1,"\u006b":2}]}"#).unwrap_err();
        assert_eq!(crate::error::Failure::from(&err).code, "invalid_input");
    }
    #[test]
    fn named_fields_and_null() {
        let mut edit = json!({"key":"a","expectedVersion":1,"clientMutationId":"edit","patch":{"summary":null}});
        assert_eq!(
            parse::<Edit>(edit.clone()).unwrap().patch.summary,
            Some(None)
        );
        for patch in [
            json!(["title", null, [], null, null]),
            json!({"title":null}),
            json!({"body":"x","bodyPatch":{"operations":[]}}),
        ] {
            edit["patch"] = patch;
            assert!(parse::<Edit>(edit.clone()).is_err());
        }
        assert!(parse::<Archive>(json!({"action":"archive","key":"a","expectedVersion":1,"clientMutationId":"archive","token":"ok","confirm":null})).is_err());
        assert!(parse::<Activity>(json!({"item":1,"expectedVersion":1,"clientMutationId":"p","action":{"type":"progress","expectedVersion":1,"summary":"x"}})).is_err());
    }
}
