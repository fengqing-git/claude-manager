//! Reads the WIT package with the parser the toolchains use, and compares it with the API.

use pretty_assertions::assert_eq;
use wit_parser::{Interface, PackageId, Resolve, SourceMap, TypeDefKind, TypeOwner};

use super::{API, EVERYTHING, repository};
use crate::model::{Api, Shape, Type};
use crate::wit;

#[test]
fn says_what_the_api_says() {
    for api in [&API, &EVERYTHING] {
        let package = Package::of(api);
        for expected in &api.interfaces {
            let interface = package.interface(expected.name);
            assert_eq!(interface.functions.len(), expected.functions.len());
            for expected in &expected.functions {
                let function = &interface.functions[&expected.wit];
                assert!(function.kind.is_async(), "{}", expected.api);
                let params: Vec<Type> = function
                    .params
                    .iter()
                    .map(|param| package.ty(&param.ty))
                    .collect();
                assert_eq!(params, Vec::from_iter(expected.params.clone()));
                let (result, error) = package.result(&function.result.unwrap());
                assert_eq!(result, expected.result);
                assert_eq!(error.as_deref(), Some("api-error"));
            }
        }
        package.check_types(api);
    }
}

#[test]
fn each_world_can_make_every_call() {
    let Package { resolve, id } = Package::of(&API);
    for world in ["app", "account"] {
        let world = &resolve.worlds[resolve.packages[id].worlds[world]];
        for interface in &API.interfaces {
            let key =
                wit_parser::WorldKey::Interface(resolve.packages[id].interfaces[interface.name]);
            assert!(world.imports.contains_key(&key), "{}", interface.name);
        }
    }
}

struct Package {
    resolve: Resolve,
    id: PackageId,
}

impl Package {
    fn of(api: &Api) -> Self {
        let mut sources = SourceMap::new();
        let copied = repository().wit.into_iter();
        let copied = copied.map(|(name, text)| (name, wit::copy(&text)));
        for (name, text) in wit::files(api).into_iter().chain(copied) {
            sources.push_str(&name, text);
        }
        let group = sources
            .parse()
            .unwrap_or_else(|(sources, error)| panic!("{}", error.render(&sources)));
        let mut resolve = Resolve::new();
        let id = resolve.push_group(group).unwrap();
        Self { resolve, id }
    }

    fn interface(&self, name: &str) -> &Interface {
        &self.resolve.interfaces[self.resolve.packages[self.id].interfaces[name]]
    }

    fn check_types(&self, api: &Api) {
        let types = &self.interface("types").types;
        assert_eq!(types.len(), api.types.len());
        for (name, definition) in &api.types {
            let kind = &self.resolve.types[types[name]].kind;
            let is_same = match (&definition.shape, kind) {
                (Shape::Alias { alias }, kind) => self.unnamed(kind) == as_wit(alias),
                (Shape::Record { record }, TypeDefKind::Record(found)) => {
                    let fields = found.fields.iter();
                    let fields = fields.map(|field| (field.name.as_str(), self.ty(&field.ty)));
                    let record = record.iter();
                    fields.eq(record.map(|field| (field.name.as_str(), as_wit(&field.ty))))
                }
                (Shape::Enum { cases }, TypeDefKind::Enum(found)) => {
                    let names = found.cases.iter().map(|case| &case.name);
                    names.eq(cases.iter().map(|case| &case.name))
                }
                (Shape::Variant { cases, .. }, TypeDefKind::Variant(found)) => {
                    let carried = |ty: &wit_parser::Type| self.ty(ty);
                    let found = found.cases.iter();
                    let found = found.map(|case| (&case.name, case.ty.as_ref().map(carried)));
                    let cases = cases.iter();
                    found.eq(cases.map(|case| (&case.name, case.ty.as_ref().map(as_wit))))
                }
                _ => false,
            };
            assert!(is_same, "{name}: {definition:?} became {kind:?}");
        }
    }

    /// What a function answers with, and the name of what it fails with.
    fn result(&self, ty: &wit_parser::Type) -> (Option<Type>, Option<String>) {
        let wit_parser::Type::Id(id) = ty else {
            panic!("{ty:?} is no result");
        };
        let TypeDefKind::Result(result) = &self.resolve.types[*id].kind else {
            panic!("{ty:?} is no result");
        };
        let error = result.err.map(|error| match error {
            wit_parser::Type::Id(id) => self.resolve.types[id].name.clone().unwrap(),
            other => panic!("{other:?} has no name"),
        });
        (result.ok.map(|ok| self.ty(&ok)), error)
    }

    /// The type in the API's words.
    fn ty(&self, ty: &wit_parser::Type) -> Type {
        let id = match ty {
            wit_parser::Type::Bool => return Type::Bool,
            wit_parser::Type::U8 => return Type::U8,
            wit_parser::Type::U16 => return Type::U16,
            wit_parser::Type::U32 => return Type::U32,
            wit_parser::Type::U64 => return Type::U64,
            wit_parser::Type::S8 => return Type::S8,
            wit_parser::Type::S16 => return Type::S16,
            wit_parser::Type::S32 => return Type::S32,
            wit_parser::Type::S64 => return Type::S64,
            wit_parser::Type::F32 => return Type::F32,
            wit_parser::Type::F64 => return Type::F64,
            wit_parser::Type::String => return Type::String,
            wit_parser::Type::Id(id) => *id,
            other => panic!("the API has no {other:?}"),
        };
        let definition = &self.resolve.types[id];
        let types = self.resolve.packages[self.id].interfaces["types"];
        match (&definition.name, &definition.kind) {
            (None, kind) => self.unnamed(kind),
            // What `use` brings into another interface stands for the type itself.
            (Some(_), TypeDefKind::Type(used))
                if definition.owner != TypeOwner::Interface(types) =>
            {
                self.ty(used)
            }
            (Some(name), _) => Type::Ref(name.clone()),
        }
    }

    fn unnamed(&self, kind: &TypeDefKind) -> Type {
        match kind {
            TypeDefKind::Type(ty) => self.ty(ty),
            TypeDefKind::Option(inner) => Type::Option(Box::new(self.ty(inner))),
            TypeDefKind::List(item) => {
                if let wit_parser::Type::Id(id) = item
                    && let TypeDefKind::Tuple(pair) = &self.resolve.types[*id].kind
                    && let [wit_parser::Type::String, value] = pair.types.as_slice()
                {
                    return Type::Map(Box::new(self.ty(value)));
                }
                Type::List(Box::new(self.ty(item)))
            }
            other => panic!("the API has no {other:?}"),
        }
    }
}

/// The type after WIT: JSON is the text it is written as.
fn as_wit(ty: &Type) -> Type {
    match ty {
        Type::Json => Type::String,
        Type::List(inner) => Type::List(Box::new(as_wit(inner))),
        Type::Option(inner) => Type::Option(Box::new(as_wit(inner))),
        Type::Map(inner) => Type::Map(Box::new(as_wit(inner))),
        other => other.clone(),
    }
}
