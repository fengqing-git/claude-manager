//! What the TypeScript declarations leave out, read from the Rust types they were made from: how
//! wide a number is, which texts are times, what an enum's variants mean, and the constants the
//! docs name.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use syn::{Expr, Fields, GenericArgument, Item, Lit, PathArguments, Visibility};
use thiserror::Error;

use crate::names::comparable;

/// The crates whose types travel on the wire.
const CRATES: [&str; 3] = ["cm-model", "cm-proto", "cm-chat-proto"];

#[derive(Debug, Error)]
pub enum SourceError {
    #[error("reading {path}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("parsing {path}")]
    Parse {
        path: PathBuf,
        #[source]
        source: syn::Error,
    },
}

/// A type TypeScript calls `number` or `string`, as Rust has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    U8,
    U16,
    U32,
    U64,
    S8,
    S16,
    S32,
    S64,
    F32,
    F64,
    /// RFC 3339 on the wire.
    Time,
}

/// A constant's value, as far as docs can say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constant {
    Number(u64),
    Text(String),
    Seconds(u64),
}

/// The public types and the constants of [`CRATES`], by name; those of the same name in
/// different modules side by side.
#[derive(Default)]
pub struct Sources {
    types: HashMap<String, Vec<Body>>,
    constants: HashMap<String, Vec<Expr>>,
}

enum Body {
    Fields(Vec<Field>),
    Wrapper(syn::Type),
    Variants(Vec<Variant>),
    Unit,
}

struct Field {
    name: String,
    ty: syn::Type,
}

struct Variant {
    name: String,
    docs: String,
    body: Body,
}

impl Sources {
    pub fn read(root: &Path) -> Result<Self, SourceError> {
        let mut sources = Self::default();
        for name in CRATES {
            sources.read_folder(&root.join("crates").join(name).join("src"))?;
        }
        Ok(sources)
    }

    fn read_folder(&mut self, folder: &Path) -> Result<(), SourceError> {
        let failed = |source| SourceError::Read {
            path: folder.to_owned(),
            source,
        };
        for entry in fs::read_dir(folder).map_err(failed)? {
            let path = entry.map_err(failed)?.path();
            if path.is_dir() {
                self.read_folder(&path)?;
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).map_err(|source| SourceError::Read {
                    path: path.clone(),
                    source,
                })?;
                self.read_text(&text)
                    .map_err(|source| SourceError::Parse { path, source })?;
            }
        }
        Ok(())
    }

    pub fn read_text(&mut self, text: &str) -> Result<(), syn::Error> {
        self.read_items(syn::parse_file(text)?.items);
        Ok(())
    }

    fn read_items(&mut self, items: Vec<Item>) {
        let is_public = |visibility: &Visibility| matches!(visibility, Visibility::Public(_));
        for item in items {
            match item {
                Item::Struct(item) if is_public(&item.vis) => {
                    let body = body(item.fields);
                    self.types
                        .entry(item.ident.to_string())
                        .or_default()
                        .push(body);
                }
                Item::Enum(item) if is_public(&item.vis) => {
                    let variants = item.variants.into_iter().map(|variant| Variant {
                        name: wire_name(&variant.ident, &variant.attrs),
                        docs: docs(&variant.attrs),
                        body: body(variant.fields),
                    });
                    let body = Body::Variants(variants.collect());
                    self.types
                        .entry(item.ident.to_string())
                        .or_default()
                        .push(body);
                }
                Item::Const(item) => {
                    let name = item.ident.to_string();
                    self.constants.entry(name).or_default().push(*item.expr);
                }
                Item::Mod(item) => {
                    if let Some((_, items)) = item.content {
                        self.read_items(items);
                    }
                }
                _ => {}
            }
        }
    }

    /// The scalar in a field of `ty`, or of its variant `case`; lists and options are looked
    /// through. `None` when there is none, or types of that name disagree.
    pub fn field(&self, ty: &str, case: Option<&str>, field: &str) -> Option<Scalar> {
        self.agreed(ty, |body| {
            let fields = match (body, case) {
                (Body::Variants(variants), Some(case)) => &find(variants, case)?.body,
                (body, None) => body,
                _ => return None,
            };
            let Body::Fields(fields) = fields else {
                return None;
            };
            let field = fields
                .iter()
                .find(|entry| entry.name == comparable(field))?;
            self.scalar(&field.ty)
        })
    }

    /// The scalar a type, or what its variant `case` holds, is a wrapper of.
    pub fn wrapped(&self, ty: &str, case: Option<&str>) -> Option<Scalar> {
        self.agreed(ty, |body| {
            let body = match (body, case) {
                (Body::Variants(variants), Some(case)) => &find(variants, case)?.body,
                (body, None) => body,
                _ => return None,
            };
            match body {
                Body::Wrapper(inner) => self.scalar(inner),
                _ => None,
            }
        })
    }

    /// The `///` of an enum's variant, empty when it has none.
    pub fn case_docs(&self, ty: &str, case: &str) -> &str {
        let bodies = self.types.get(ty).into_iter().flatten();
        bodies
            .filter_map(|body| match body {
                Body::Variants(variants) => find(variants, case),
                _ => None,
            })
            .map(|variant| variant.docs.as_str())
            .next()
            .unwrap_or_default()
    }

    /// `None` for a constant that is no number, text or time span, and when those of that name
    /// disagree.
    pub fn constant(&self, name: &str) -> Option<Constant> {
        let mut values = self
            .constants
            .get(name)?
            .iter()
            .map(|value| self.value(value));
        let first = values.next()??;
        values
            .all(|other| other.as_ref() == Some(&first))
            .then_some(first)
    }

    fn value(&self, expression: &Expr) -> Option<Constant> {
        match expression {
            Expr::Lit(literal) => match &literal.lit {
                Lit::Int(number) => number.base10_parse().ok().map(Constant::Number),
                Lit::Str(text) => Some(Constant::Text(text.value())),
                _ => None,
            },
            Expr::Binary(binary) if matches!(binary.op, syn::BinOp::Mul(_)) => {
                let (Constant::Number(left), Constant::Number(right)) =
                    (self.value(&binary.left)?, self.value(&binary.right)?)
                else {
                    return None;
                };
                left.checked_mul(right).map(Constant::Number)
            }
            Expr::Paren(inner) => self.value(&inner.expr),
            Expr::Path(path) => self.constant(&path.path.segments.last()?.ident.to_string()),
            Expr::Call(call) => {
                let Expr::Path(function) = &*call.func else {
                    return None;
                };
                let is_seconds = function.path.segments.last()?.ident == "from_secs";
                match self.value(call.args.first()?)? {
                    Constant::Number(seconds) if is_seconds => Some(Constant::Seconds(seconds)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn agreed(&self, ty: &str, scalar: impl Fn(&Body) -> Option<Scalar>) -> Option<Scalar> {
        let mut found = self.types.get(ty)?.iter().filter_map(scalar);
        let first = found.next()?;
        found.all(|other| other == first).then_some(first)
    }

    /// What is inside `ty` after looking through lists, options, boxes, maps and wrappers.
    pub fn scalar(&self, ty: &syn::Type) -> Option<Scalar> {
        let syn::Type::Path(path) = ty else {
            return None;
        };
        let last = path.path.segments.last()?;
        Some(match last.ident.to_string().as_str() {
            "u8" | "NonZeroU8" => Scalar::U8,
            "u16" | "NonZeroU16" => Scalar::U16,
            "u32" | "NonZeroU32" => Scalar::U32,
            "u64" | "NonZeroU64" | "usize" | "NonZeroUsize" => Scalar::U64,
            "i8" => Scalar::S8,
            "i16" => Scalar::S16,
            "i32" => Scalar::S32,
            "i64" | "isize" => Scalar::S64,
            "f32" => Scalar::F32,
            "f64" => Scalar::F64,
            "Timestamp" => Scalar::Time,
            name => match &last.arguments {
                PathArguments::AngleBracketed(arguments) => {
                    let mut types = arguments.args.iter().filter_map(|argument| match argument {
                        GenericArgument::Type(ty) => Some(ty),
                        _ => None,
                    });
                    return self.scalar(types.next_back()?);
                }
                _ => return self.wrapped(name, None),
            },
        })
    }
}

fn find<'a>(variants: &'a [Variant], case: &str) -> Option<&'a Variant> {
    let case = comparable(case);
    variants.iter().find(|variant| variant.name == case)
}

fn body(fields: Fields) -> Body {
    match fields {
        Fields::Named(fields) => Body::Fields(
            fields
                .named
                .into_iter()
                .filter_map(|field| {
                    Some(Field {
                        name: wire_name(field.ident.as_ref()?, &field.attrs),
                        ty: field.ty,
                    })
                })
                .collect(),
        ),
        Fields::Unnamed(fields) if fields.unnamed.len() == 1 => fields
            .unnamed
            .into_iter()
            .next()
            .map_or(Body::Unit, |field| Body::Wrapper(field.ty)),
        _ => Body::Unit,
    }
}

/// The name serde gives it, as [`comparable`] has it.
fn wire_name(ident: &syn::Ident, attributes: &[syn::Attribute]) -> String {
    let mut name = ident.to_string();
    for attribute in attributes {
        if !attribute.path().is_ident("serde") {
            continue;
        }
        // Attributes this does not read end the search early; none of them comes before a name.
        let _ = attribute.parse_nested_meta(|meta| {
            if meta.input.peek(syn::Token![=]) {
                let value: Expr = meta.value()?.parse()?;
                if let (true, Expr::Lit(literal)) = (meta.path.is_ident("rename"), value)
                    && let Lit::Str(text) = literal.lit
                {
                    name = text.value();
                }
            }
            Ok(())
        });
    }
    comparable(&name)
}

fn docs(attributes: &[syn::Attribute]) -> String {
    let mut lines = Vec::new();
    for attribute in attributes {
        if let syn::Meta::NameValue(pair) = &attribute.meta
            && pair.path.is_ident("doc")
            && let Expr::Lit(literal) = &pair.value
            && let Lit::Str(text) = &literal.lit
        {
            let line = text.value();
            lines.push(line.strip_prefix(' ').unwrap_or(&line).to_owned());
        }
    }
    lines.join("\n")
}

#[cfg(test)]
#[path = "rust_tests.rs"]
mod tests;
