//! WIT values to the app's JSON and back, by api.json and the component's own types alone, the way
//! the app's plugin host does it; and whole JSON values of a type from the few fields a scenario
//! gives.

use serde_json::{Map, Value};
use wasmtime::component::{Type, Val};
use wasmtime::error::Context as _;
use wasmtime::{Result, bail, format_err};

pub struct Api(pub Value);

impl Api {
    fn definition(&self, name: &str) -> Result<&Value> {
        self.0["types"]
            .get(name)
            .with_context(|| format!("api.json has no type {name}"))
    }

    pub fn interfaces(&self) -> Result<&Vec<Value>> {
        self.0["interfaces"]
            .as_array()
            .context("api.json has no interfaces")
    }

    /// The event of this public name.
    pub fn event(&self, name: &str) -> Option<&Value> {
        self.0["events"]
            .as_array()?
            .iter()
            .find(|event| event["api"] == name)
    }

    /// What a plugin passed, as the app reads it.
    pub fn to_json(&self, ty: &Value, val: &Val) -> Result<Value> {
        if let Some(name) = ty.as_str() {
            return Ok(match (name, val) {
                ("json", Val::String(text)) => serde_json::from_str(text)?,
                ("string", Val::String(text)) => Value::from(text.as_str()),
                ("bool", Val::Bool(value)) => Value::from(*value),
                ("u8", Val::U8(value)) => Value::from(*value),
                ("u16", Val::U16(value)) => Value::from(*value),
                ("u32", Val::U32(value)) => Value::from(*value),
                ("u64", Val::U64(value)) => Value::from(*value),
                ("s8", Val::S8(value)) => Value::from(*value),
                ("s16", Val::S16(value)) => Value::from(*value),
                ("s32", Val::S32(value)) => Value::from(*value),
                ("s64", Val::S64(value)) => Value::from(*value),
                ("f32", Val::Float32(value)) => Value::from(*value),
                ("f64", Val::Float64(value)) => Value::from(*value),
                _ => bail!("{val:?} is no {name}"),
            });
        }
        let (kind, inner) = only(ty)?;
        Ok(match (kind, val) {
            ("option", Val::Option(None)) => Value::Null,
            ("option", Val::Option(Some(val))) => self.to_json(inner, val)?,
            ("list", Val::List(items)) => Value::Array(
                items
                    .iter()
                    .map(|val| self.to_json(inner, val))
                    .collect::<Result<_>>()?,
            ),
            ("map", Val::List(pairs)) => {
                let mut object = Map::new();
                for pair in pairs {
                    let Val::Tuple(pair) = pair else {
                        bail!("{pair:?} is no pair")
                    };
                    let [Val::String(key), val] = pair.as_slice() else {
                        bail!("{pair:?} is no pair")
                    };
                    object.insert(key.clone(), self.to_json(inner, val)?);
                }
                Value::Object(object)
            }
            ("ref", val) => self.defined_to_json(text(inner)?, val)?,
            _ => bail!("{val:?} is no {ty}"),
        })
    }

    fn defined_to_json(&self, name: &str, val: &Val) -> Result<Value> {
        let definition = self.definition(name)?;
        if let Some(alias) = definition.get("alias") {
            return self.to_json(alias, val);
        }
        match val {
            Val::Record(fields) => {
                let mut object = Map::new();
                for (name, val) in fields {
                    let field = find(&definition["record"], "name", name)?;
                    let json = self.to_json(&field["type"], val)?;
                    if !(json.is_null() && field.get("optional").is_some()) {
                        object.insert(text(&field["wire"])?.to_owned(), json);
                    }
                }
                Ok(Value::Object(object))
            }
            Val::Enum(case) => {
                let case = find(&definition["enum"], "name", case)?;
                Ok(case
                    .get("wire")
                    .context("unknown is for answers only")?
                    .clone())
            }
            Val::Variant(case, payload) => {
                let case = find(&definition["variant"], "name", case)?;
                let wire = case
                    .get("wire")
                    .context("unknown is for answers only")?
                    .clone();
                let carried = match (case.get("type"), payload) {
                    (Some(ty), Some(val)) => Some(self.to_json(ty, val)?),
                    (None, None) => None,
                    _ => bail!("{val:?} is no {name}"),
                };
                tagged(definition, wire, carried)
            }
            _ => bail!("{val:?} is no {name}"),
        }
    }

    /// The app's answer as the plugin takes it. `wit` is the type in the plugin's own component:
    /// what that does not know is left out.
    pub fn to_val(&self, ty: &Value, json: &Value, wit: &Type) -> Result<Val> {
        let unfit = || format_err!("{json} is no {ty}");
        if let Some(name) = ty.as_str() {
            let unsigned = || json.as_u64().ok_or_else(unfit);
            let signed = || json.as_i64().ok_or_else(unfit);
            return Ok(match name {
                "json" => Val::String(json.to_string()),
                "string" => Val::String(json.as_str().ok_or_else(unfit)?.to_owned()),
                "bool" => Val::Bool(json.as_bool().ok_or_else(unfit)?),
                "u8" => Val::U8(unsigned()?.try_into()?),
                "u16" => Val::U16(unsigned()?.try_into()?),
                "u32" => Val::U32(unsigned()?.try_into()?),
                "u64" => Val::U64(unsigned()?),
                "s8" => Val::S8(signed()?.try_into()?),
                "s16" => Val::S16(signed()?.try_into()?),
                "s32" => Val::S32(signed()?.try_into()?),
                "s64" => Val::S64(signed()?),
                "f32" => Val::Float32(json.as_f64().ok_or_else(unfit)? as f32),
                "f64" => Val::Float64(json.as_f64().ok_or_else(unfit)?),
                _ => bail!("no type {name}"),
            });
        }
        let (kind, inner) = only(ty)?;
        Ok(match kind {
            "option" if json.is_null() => Val::Option(None),
            "option" => Val::Option(Some(Box::new(self.to_val(
                inner,
                json,
                &wit.unwrap_option().ty(),
            )?))),
            "list" => {
                let item = wit.unwrap_list().ty();
                let items = json.as_array().ok_or_else(unfit)?.iter();
                Val::List(
                    items
                        .map(|json| self.to_val(inner, json, &item))
                        .collect::<Result<_>>()?,
                )
            }
            "map" => {
                let pair = wit.unwrap_list().ty();
                let value = pair.unwrap_tuple().types().nth(1).context("a pair")?;
                let entries = json.as_object().ok_or_else(unfit)?.iter();
                let pairs = entries.map(|(key, json)| {
                    Ok(Val::Tuple(vec![
                        Val::String(key.clone()),
                        self.to_val(inner, json, &value)?,
                    ]))
                });
                Val::List(pairs.collect::<Result<_>>()?)
            }
            "ref" => self.defined_to_val(text(inner)?, json, wit)?,
            _ => bail!("no type {kind}"),
        })
    }

    fn defined_to_val(&self, name: &str, json: &Value, wit: &Type) -> Result<Val> {
        let definition = self.definition(name)?;
        if let Some(alias) = definition.get("alias") {
            return self.to_val(alias, json, wit);
        }
        match wit {
            Type::Record(record) => {
                let mut fields = Vec::new();
                for known in record.fields() {
                    let field = find(&definition["record"], "name", known.name)?;
                    let json = json.get(text(&field["wire"])?).unwrap_or(&Value::Null);
                    let val = self.to_val(&field["type"], json, &known.ty);
                    fields.push((
                        known.name.to_owned(),
                        val.with_context(|| format!("{name}.{}", known.name))?,
                    ));
                }
                Ok(Val::Record(fields))
            }
            Type::Enum(known) => {
                let wire = text(json)?;
                let case =
                    find(&definition["enum"], "wire", wire).and_then(|case| text(&case["name"]));
                let case = case.unwrap_or("unknown");
                let has = |case: &str| known.names().any(|name| name == case);
                match [case, "unknown"].into_iter().find(|case| has(case)) {
                    Some(case) => Ok(Val::Enum(case.to_owned())),
                    None => bail!("this plugin does not know {name}.{wire}"),
                }
            }
            Type::Variant(known) => {
                let (case, carried) = self.variant_case(definition, json)?;
                let case_name = text(&case["name"])?;
                let Some(own) = known.cases().find(|own| own.name == case_name) else {
                    if known.cases().any(|own| own.name == "unknown") {
                        return Ok(Val::Variant("unknown".to_owned(), None));
                    }
                    bail!("this plugin does not know {name}.{case_name}");
                };
                let payload = match (case.get("type"), own.ty) {
                    (Some(ty), Some(own)) => Some(Box::new(self.to_val(ty, carried, &own)?)),
                    _ => None,
                };
                Ok(Val::Variant(case_name.to_owned(), payload))
            }
            other => bail!("{name} is {other:?} in this plugin"),
        }
    }

    fn variant_case<'a>(
        &'a self,
        definition: &'a Value,
        json: &'a Value,
    ) -> Result<(&'a Value, &'a Value)> {
        let cases = &definition["variant"];
        let tag = definition.get("tag").map(text).transpose()?;
        let content = definition.get("content").map(text).transpose()?;
        Ok(match (tag, json) {
            (Some(tag), json) => {
                let case = find(cases, "wire", text(&json[tag])?)?;
                (case, content.map_or(json, |content| &json[content]))
            }
            (None, Value::String(wire)) => (find(cases, "wire", wire)?, &Value::Null),
            (None, json) => {
                let (wire, carried) = only(json)?;
                (find(cases, "wire", wire)?, carried)
            }
        })
    }

    /// A whole value of `ty` in the app's JSON: what `partial` gives, and the least that fits for
    /// the rest. A key `partial` has that the type does not is an error, to catch slips in
    /// scenarios.
    pub fn fill(&self, ty: &Value, partial: Option<&Value>) -> Result<Value> {
        if let Some(name) = ty.as_str() {
            return Ok(match (name, partial) {
                (_, Some(value)) => value.clone(),
                ("string", None) => Value::from(""),
                ("bool", None) => Value::from(false),
                ("json", None) => Value::Null,
                (_, None) => Value::from(0),
            });
        }
        let (kind, inner) = only(ty)?;
        Ok(match (kind, partial) {
            ("option", None | Some(Value::Null)) => Value::Null,
            ("option", Some(value)) => self.fill(inner, Some(value))?,
            ("list", None) => Value::Array(Vec::new()),
            ("list", Some(Value::Array(items))) => Value::Array(
                items
                    .iter()
                    .map(|item| self.fill(inner, Some(item)))
                    .collect::<Result<_>>()?,
            ),
            ("map", None) => Value::Object(Map::new()),
            ("map", Some(Value::Object(entries))) => Value::Object(
                entries
                    .iter()
                    .map(|(key, value)| Ok((key.clone(), self.fill(inner, Some(value))?)))
                    .collect::<Result<_>>()?,
            ),
            ("ref", partial) => self.fill_defined(text(inner)?, partial)?,
            (_, Some(partial)) => bail!("{partial} is no {ty}"),
            _ => bail!("no type {kind}"),
        })
    }

    fn fill_defined(&self, name: &str, partial: Option<&Value>) -> Result<Value> {
        let definition = self.definition(name)?;
        if let Some(alias) = definition.get("alias") {
            return self.fill(alias, partial);
        }
        if let Some(fields) = definition.get("record").and_then(Value::as_array) {
            let given = match partial {
                None => &Map::new(),
                Some(Value::Object(given)) => given,
                Some(other) => bail!("{other} is no {name}"),
            };
            for key in given.keys() {
                if !fields.iter().any(|field| field["wire"] == key.as_str()) {
                    bail!("{name} has no field {key}");
                }
            }
            let mut object = Map::new();
            for field in fields {
                let wire = text(&field["wire"])?;
                match given.get(wire) {
                    Some(value) => {
                        let value = self
                            .fill(&field["type"], Some(value))
                            .with_context(|| format!("{name}.{wire}"))?;
                        object.insert(wire.to_owned(), value);
                    }
                    None if field.get("optional").is_some() => {}
                    None => {
                        object.insert(wire.to_owned(), self.fill(&field["type"], None)?);
                    }
                }
            }
            return Ok(Value::Object(object));
        }
        if let Some(cases) = definition.get("enum").and_then(Value::as_array) {
            return Ok(match partial {
                Some(value) => {
                    find(&definition["enum"], "wire", text(value)?)
                        .with_context(|| format!("{name} has no case {value}"))?;
                    value.clone()
                }
                None => cases
                    .iter()
                    .find_map(|case| case.get("wire"))
                    .context("an enum with no case")?
                    .clone(),
            });
        }
        let cases = definition["variant"]
            .as_array()
            .with_context(|| format!("{name} is of no kind"))?;
        let Some(partial) = partial else {
            let case = cases
                .iter()
                .find(|case| case.get("wire").is_some() && case.get("type").is_none());
            let case = case
                .or_else(|| cases.iter().find(|case| case.get("wire").is_some()))
                .context("no case")?;
            let carried = case.get("type").map(|ty| self.fill(ty, None)).transpose()?;
            return tagged(definition, case["wire"].clone(), carried);
        };
        let (case, carried) = self.variant_case(definition, partial)?;
        let carried = match case.get("type") {
            Some(ty) => {
                let mut carried = carried.clone();
                // The tag sits among the fields of what a case carries when there is no `content`.
                if let (Some(tag), None, Value::Object(fields)) = (
                    definition.get("tag").and_then(Value::as_str),
                    definition.get("content"),
                    &mut carried,
                ) {
                    fields.remove(tag);
                }
                Some(self.fill(ty, Some(&carried))?)
            }
            None => None,
        };
        tagged(definition, case["wire"].clone(), carried)
    }
}

/// A variant's case as `api/README.md` writes it.
fn tagged(definition: &Value, wire: Value, carried: Option<Value>) -> Result<Value> {
    let tag = definition.get("tag").map(text).transpose()?;
    let content = definition.get("content").map(text).transpose()?;
    Ok(match (tag, content, carried) {
        (None, _, None) => wire,
        (None, _, Some(json)) => Value::from_iter([(text(&wire)?.to_owned(), json)]),
        (Some(tag), _, None) => Value::from_iter([(tag.to_owned(), wire)]),
        (Some(tag), Some(content), Some(json)) => {
            Value::from_iter([(tag.to_owned(), wire), (content.to_owned(), json)])
        }
        (Some(tag), None, Some(Value::Object(fields))) => {
            let mut object = Map::from_iter([(tag.to_owned(), wire)]);
            object.extend(fields);
            Value::Object(object)
        }
        (Some(_), None, Some(json)) => bail!("{json} can't stand beside a tag"),
    })
}

fn text(json: &Value) -> Result<&str> {
    json.as_str().with_context(|| format!("{json} is no text"))
}

fn only(json: &Value) -> Result<(&str, &Value)> {
    let object = json
        .as_object()
        .with_context(|| format!("{json} is no object"))?;
    let (key, value) = object.iter().next().context("an empty object")?;
    Ok((key, value))
}

fn find<'a>(members: &'a Value, key: &str, value: &str) -> Result<&'a Value> {
    let members = members.as_array().context("no members")?;
    let mut members = members.iter();
    members
        .find(|member| member[key] == value)
        .with_context(|| format!("no member {value}"))
}
