//! Turns the types the open methods and events use into public ones: TypeScript says what is on
//! the wire, the Rust sources how wide the numbers are, `overrides.toml` what a name becomes.

use std::collections::{BTreeMap, HashMap};

use thiserror::Error;

use crate::model::{Case, Field, Shape, Tagging, Type, TypeDef};
use crate::names::is_name;
use crate::place::Place;
use crate::prose::Prose;
use crate::repository::Repository;
use crate::rust::Scalar;
use crate::ts::{Key, Ts};
use crate::union::{Member, Payload, member};

const TIME: &str = "timestamp";
const TIME_DOCS: &str =
    "A time in UTC, written as RFC 3339 has it, such as `2026-12-12T09:30:00Z`.";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TypeError {
    #[error("no declaration of {0}; run 'just gen'")]
    Missing(String),
    #[error("the Rust sources do not say how wide the number {0} is")]
    Number(String),
    #[error("{place}: {what} is not a type this can make public")]
    Unsupported { place: String, what: String },
    #[error("{0} contains itself, which WIT has no types for")]
    Recursive(String),
    #[error("{first} and {second} would both be called {name}")]
    Collision {
        name: String,
        first: String,
        second: String,
    },
    #[error("{place}: {name:?} is no WIT name")]
    NotAName { place: String, name: String },
}

pub struct Types<'a> {
    repository: &'a Repository,
    prose: &'a Prose<'a>,
    defined: BTreeMap<String, TypeDef>,
    /// What each public name was made from, to notice two that become one.
    origins: HashMap<String, String>,
    /// The types being defined, outermost first.
    open: Vec<String>,
}

impl<'a> Types<'a> {
    pub fn new(repository: &'a Repository, prose: &'a Prose<'a>) -> Self {
        Self {
            repository,
            prose,
            defined: BTreeMap::new(),
            origins: HashMap::new(),
            open: Vec::new(),
        }
    }

    pub fn defined(self) -> BTreeMap<String, TypeDef> {
        self.defined
    }

    /// The type a method takes or answers with, as the method table writes it; `None` for `()`.
    pub fn of_method(&mut self, rust: &str) -> Result<Option<Type>, TypeError> {
        let unsupported = || TypeError::Unsupported {
            place: "the method table".to_owned(),
            what: rust.to_owned(),
        };
        let ty = syn::parse_str::<syn::Type>(rust).map_err(|_| unsupported())?;
        if matches!(&ty, syn::Type::Tuple(tuple) if tuple.elems.is_empty()) {
            return Ok(None);
        }
        self.of_rust(&ty).map(Some)
    }

    fn of_rust(&mut self, ty: &syn::Type) -> Result<Type, TypeError> {
        let unsupported = |what: &str| TypeError::Unsupported {
            place: "the method table".to_owned(),
            what: what.to_owned(),
        };
        let syn::Type::Path(path) = ty else {
            return Err(unsupported("a type that is no path"));
        };
        let Some(last) = path.path.segments.last() else {
            return Err(unsupported("an empty path"));
        };
        let name = last.ident.to_string();
        if let syn::PathArguments::AngleBracketed(arguments) = &last.arguments {
            let Some(syn::GenericArgument::Type(inner)) = arguments.args.first() else {
                return Err(unsupported(&name));
            };
            let inner = self.of_rust(inner)?;
            return match name.as_str() {
                "Vec" => Ok(Type::List(Box::new(inner))),
                "Option" => Ok(Type::Option(Box::new(inner))),
                "Box" => Ok(inner),
                _ => Err(unsupported(&name)),
            };
        }
        match name.as_str() {
            "String" => Ok(Type::String),
            "bool" => Ok(Type::Bool),
            "Value" => Ok(Type::Json),
            _ => self.named(&name, &[]),
        }
    }

    /// The type of an event's payload, as the TypeScript declaration of `Event` has it.
    pub fn of_event(&mut self, event: &str, payload: &Ts) -> Result<Type, TypeError> {
        self.of_ts(
            payload,
            Place {
                ty: "Event",
                case: Some(event),
                field: None,
            },
        )
    }

    fn of_ts(&mut self, ty: &Ts, place: Place<'_>) -> Result<Type, TypeError> {
        Ok(match ty {
            Ts::String => match place.scalar(&self.repository.sources) {
                Some(Scalar::Time) => self.time()?,
                _ => Type::String,
            },
            Ts::Number => match place.scalar(&self.repository.sources) {
                Some(Scalar::U8) => Type::U8,
                Some(Scalar::U16) => Type::U16,
                Some(Scalar::U32) => Type::U32,
                Some(Scalar::U64) => Type::U64,
                Some(Scalar::S8) => Type::S8,
                Some(Scalar::S16) => Type::S16,
                Some(Scalar::S32) => Type::S32,
                Some(Scalar::S64) => Type::S64,
                Some(Scalar::F32) => Type::F32,
                Some(Scalar::F64) => Type::F64,
                Some(Scalar::Time) | None => return Err(TypeError::Number(place.to_string())),
            },
            Ts::Boolean => Type::Bool,
            Ts::Unknown => Type::Json,
            Ts::Array(item) => Type::List(Box::new(self.of_ts(item, place)?)),
            Ts::Map(value) => Type::Map(Box::new(self.of_ts(value, place)?)),
            Ts::Named(name, arguments) => self.named(name, arguments)?,
            Ts::Union(members) => match members.as_slice() {
                [inner, Ts::Null] => Type::Option(Box::new(self.of_ts(inner, place)?)),
                _ => return Err(place.unsupported(ty)),
            },
            Ts::Null | Ts::Literal(_) | Ts::Object(_) | Ts::Intersection(_) => {
                return Err(place.unsupported(ty));
            }
        })
    }

    fn time(&mut self) -> Result<Type, TypeError> {
        let shape = Shape::Alias {
            alias: Type::String,
        };
        self.define(
            TIME.to_owned(),
            "jiff::Timestamp",
            shape,
            TIME_DOCS.to_owned(),
        )?;
        Ok(Type::Ref(TIME.to_owned()))
    }

    /// A reference to a declared type, defined on the way when it is the first.
    fn named(&mut self, name: &str, arguments: &[Ts]) -> Result<Type, TypeError> {
        let declaration = self
            .repository
            .declarations
            .get(name)
            .ok_or_else(|| TypeError::Missing(name.to_owned()))?;
        let mut origin = name.to_owned();
        let mut public = self.repository.overrides.type_name(name);
        for argument in arguments {
            let argument = match argument {
                Ts::String => "string",
                Ts::Named(name, inner) if inner.is_empty() => name,
                other => {
                    return Err(TypeError::Unsupported {
                        place: name.to_owned(),
                        what: format!("{other:?}"),
                    });
                }
            };
            origin = format!("{origin}<{argument}>");
            public = format!("{public}-{}", self.repository.overrides.name(argument));
        }
        if self.open.contains(&origin) {
            return Err(TypeError::Recursive(origin));
        }
        if self.origins.get(&public) != Some(&origin) {
            self.open.push(origin.clone());
            let ty = declaration.ty.with(&declaration.parameters, arguments);
            let shape = self.shape(name, &public, &ty)?;
            self.open.pop();
            let docs = self.prose.public(&declaration.docs);
            self.define(public.clone(), &origin, shape, docs)?;
        }
        Ok(Type::Ref(public))
    }

    fn define(
        &mut self,
        name: String,
        origin: &str,
        shape: Shape,
        docs: String,
    ) -> Result<(), TypeError> {
        if !is_name(&name) {
            return Err(TypeError::NotAName {
                place: origin.to_owned(),
                name,
            });
        }
        if let Some(first) = self.origins.insert(name.clone(), origin.to_owned())
            && first != origin
        {
            return Err(TypeError::Collision {
                name,
                first,
                second: origin.to_owned(),
            });
        }
        self.defined.insert(name, TypeDef { shape, docs });
        Ok(())
    }

    fn shape(&mut self, name: &str, public: &str, ty: &Ts) -> Result<Shape, TypeError> {
        let place = Place {
            ty: name,
            case: None,
            field: None,
        };
        match ty {
            Ts::Object(keys) if !keys.iter().any(|key| key.is_quoted) => Ok(Shape::Record {
                record: self.record(keys, place)?,
            }),
            Ts::Literal(_) | Ts::Object(_) => self.union(public, std::slice::from_ref(ty), place),
            Ts::Union(members) if !members.contains(&Ts::Null) => {
                self.union(public, members, place)
            }
            _ => Ok(Shape::Alias {
                alias: self.of_ts(ty, place)?,
            }),
        }
    }

    fn record(&mut self, keys: &[Key], place: Place<'_>) -> Result<Vec<Field>, TypeError> {
        let mut record: Vec<Field> = Vec::new();
        for key in keys {
            let place = Place {
                field: Some(&key.name),
                ..place
            };
            let mut ty = self.of_ts(&key.ty, place)?;
            if key.is_optional {
                if matches!(ty, Type::Option(_)) {
                    // Missing and `null` would mean different things; `option` has room for one.
                    return Err(place.unsupported(&key.ty));
                }
                ty = Type::Option(Box::new(ty));
            }
            let name = self.member_name(&key.name, place, |name| {
                record
                    .iter()
                    .find(|field| field.name == name)
                    .map(|field| field.wire.clone())
            })?;
            record.push(Field {
                name,
                wire: key.name.clone(),
                ty,
                optional: key.is_optional,
                docs: self.prose.public(&key.docs),
            });
        }
        if record.is_empty() {
            return Err(place.unsupported(&Ts::Object(Vec::new())));
        }
        Ok(record)
    }

    fn union(
        &mut self,
        public: &str,
        members: &[Ts],
        place: Place<'_>,
    ) -> Result<Shape, TypeError> {
        let mut cases: Vec<Case> = Vec::new();
        let mut tagging = Tagging::default();
        for (index, ty) in members.iter().enumerate() {
            let Member {
                wire,
                payload,
                tagging: own,
            } = member(ty).ok_or_else(|| place.unsupported(ty))?;
            if index > 0 && own.tag != tagging.tag {
                return Err(place.unsupported(ty));
            }
            tagging.tag = own.tag;
            tagging.content = own.content.or(tagging.content);
            let place = Place {
                case: Some(wire),
                ..place
            };
            let name = self.member_name(wire, place, |name| {
                cases
                    .iter()
                    .find(|case| case.name == name)
                    .and_then(|case| case.wire.clone())
            })?;
            let ty = match payload {
                Payload::Nothing => None,
                Payload::Type(ty) => Some(self.of_ts(ty, place)?),
                Payload::Keys(keys) => {
                    let record = self.record(keys, place)?;
                    let own = format!("{public}-{name}");
                    let docs = String::new();
                    self.define(
                        own.clone(),
                        &place.to_string(),
                        Shape::Record { record },
                        docs,
                    )?;
                    Some(Type::Ref(own))
                }
            };
            cases.push(Case {
                name,
                wire: Some(wire.to_owned()),
                ty,
                docs: self
                    .prose
                    .public(self.repository.sources.case_docs(place.ty, wire)),
            });
        }
        let is_plain = tagging.tag.is_none() && cases.iter().all(|case| case.ty.is_none());
        Ok(if is_plain {
            Shape::Enum { cases }
        } else {
            Shape::Variant { cases, tagging }
        })
    }

    /// The public name of a field or case, which has to differ from the ones before it.
    fn member_name(
        &self,
        wire: &str,
        place: Place<'_>,
        taken: impl Fn(&str) -> Option<String>,
    ) -> Result<String, TypeError> {
        let name = self.repository.overrides.name(wire);
        if !is_name(&name) {
            return Err(TypeError::NotAName {
                place: place.to_string(),
                name,
            });
        }
        match taken(&name) {
            Some(first) => Err(TypeError::Collision {
                name,
                first,
                second: place.to_string(),
            }),
            None => Ok(name),
        }
    }
}
