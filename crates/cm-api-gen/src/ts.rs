//! Reads the TypeScript declarations `just gen` writes. They say what travels on the wire: the
//! names, the tags of unions and which keys may be missing. Only what ts-rs writes is
//! understood; anything else is an error rather than a guess.

use thiserror::Error;

use crate::token::{Token, TokenError, tokens};

/// One `export type`.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub name: String,
    /// Its type parameters' names.
    pub parameters: Vec<String>,
    pub docs: String,
    pub ty: Ts,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ts {
    String,
    Number,
    Boolean,
    Unknown,
    Null,
    Literal(String),
    Array(Box<Ts>),
    /// An object with any text as keys.
    Map(Box<Ts>),
    /// Another declaration, with what stands for its type parameters.
    Named(String, Vec<Ts>),
    Object(Vec<Key>),
    Union(Vec<Ts>),
    Intersection(Vec<Ts>),
}

/// One key of an object type.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub name: String,
    /// ts-rs quotes the keys a union is told apart by, and no others of these types.
    pub is_quoted: bool,
    /// The key may be missing (`name?:`).
    pub is_optional: bool,
    pub docs: String,
    pub ty: Ts,
}

impl Ts {
    /// The first key or literal in it that passes `test`.
    pub fn find_name(&self, test: &impl Fn(&str) -> bool) -> Option<&str> {
        match self {
            Self::Literal(text) => Some(text.as_str()).filter(|text| test(text)),
            Self::Array(inner) | Self::Map(inner) => inner.find_name(test),
            Self::Object(keys) => keys.iter().find_map(|key| {
                let name = Some(key.name.as_str()).filter(|name| test(name));
                name.or_else(|| key.ty.find_name(test))
            }),
            Self::Named(_, members) | Self::Union(members) | Self::Intersection(members) => {
                members.iter().find_map(|member| member.find_name(test))
            }
            Self::String | Self::Number | Self::Boolean | Self::Unknown | Self::Null => None,
        }
    }

    /// The type with `arguments` in place of the type parameters `parameters`.
    pub fn with(&self, parameters: &[String], arguments: &[Ts]) -> Self {
        let all = |members: &[Self]| {
            members
                .iter()
                .map(|member| member.with(parameters, arguments))
                .collect()
        };
        match self {
            Self::Named(name, inner) => {
                let argument = parameters.iter().position(|parameter| parameter == name);
                match argument.and_then(|index| arguments.get(index)) {
                    Some(argument) => argument.clone(),
                    None => Self::Named(name.clone(), all(inner)),
                }
            }
            Self::Array(inner) => Self::Array(Box::new(inner.with(parameters, arguments))),
            Self::Map(inner) => Self::Map(Box::new(inner.with(parameters, arguments))),
            Self::Object(keys) => {
                let keys = keys.iter().map(|key| Key {
                    ty: key.ty.with(parameters, arguments),
                    ..key.clone()
                });
                Self::Object(keys.collect())
            }
            Self::Union(members) => Self::Union(all(members)),
            Self::Intersection(members) => Self::Intersection(all(members)),
            other => other.clone(),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    #[error(transparent)]
    Token(#[from] TokenError),
    #[error("expected {expected}, found {found}")]
    Unexpected { expected: String, found: String },
    #[error("objects keyed by {0} are not supported, only by string")]
    MapKey(String),
}

/// The declaration a generated file holds.
pub fn parse(text: &str) -> Result<Declaration, ParseError> {
    let mut parser = Parser {
        tokens: tokens(text)?,
        at: 0,
    };
    while parser.eat_word("import") {
        while !parser.eat(';') {
            parser.next("';'")?;
        }
    }
    let declaration = parser.declaration()?;
    match parser.peek() {
        None => Ok(declaration),
        Some(_) => Err(parser.unexpected("the end of the file")),
    }
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn declaration(&mut self) -> Result<Declaration, ParseError> {
        let docs = self.docs();
        self.expect_word("export")?;
        self.expect_word("type")?;
        let name = self.word("a name")?;
        let mut parameters = Vec::new();
        if self.eat('<') {
            parameters.push(self.word("a type parameter")?);
            while self.eat(',') {
                parameters.push(self.word("a type parameter")?);
            }
            self.expect('>')?;
        }
        self.expect('=')?;
        let ty = self.union()?;
        self.expect(';')?;
        Ok(Declaration {
            name,
            parameters,
            docs,
            ty,
        })
    }

    fn union(&mut self) -> Result<Ts, ParseError> {
        let first = self.intersection()?;
        if self.peek() != Some(&Token::Mark('|')) {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat('|') {
            members.push(self.intersection()?);
        }
        Ok(Ts::Union(members))
    }

    fn intersection(&mut self) -> Result<Ts, ParseError> {
        let first = self.single()?;
        if self.peek() != Some(&Token::Mark('&')) {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat('&') {
            members.push(self.single()?);
        }
        Ok(Ts::Intersection(members))
    }

    fn single(&mut self) -> Result<Ts, ParseError> {
        match self.next("a type")? {
            Token::Text(text) => Ok(Ts::Literal(text)),
            Token::Mark('(') => {
                let inner = self.union()?;
                self.expect(')')?;
                Ok(inner)
            }
            Token::Mark('{') => self.object(),
            Token::Word(word) => self.named(word),
            _ => {
                self.at -= 1;
                Err(self.unexpected("a type"))
            }
        }
    }

    fn named(&mut self, word: String) -> Result<Ts, ParseError> {
        match word.as_str() {
            "string" => return Ok(Ts::String),
            "number" => return Ok(Ts::Number),
            "boolean" => return Ok(Ts::Boolean),
            "unknown" => return Ok(Ts::Unknown),
            "null" => return Ok(Ts::Null),
            _ => {}
        }
        let mut arguments = Vec::new();
        if self.eat('<') {
            arguments.push(self.union()?);
            while self.eat(',') {
                arguments.push(self.union()?);
            }
            self.expect('>')?;
        }
        match (word.as_str(), arguments.as_slice()) {
            ("Array", [item]) => Ok(Ts::Array(Box::new(item.clone()))),
            ("Record", [Ts::String, value]) => Ok(Ts::Map(Box::new(value.clone()))),
            // How ts-rs writes a type without fields.
            ("Record", [_, Ts::Named(never, _)]) if never == "never" => Ok(Ts::Object(Vec::new())),
            _ => Ok(Ts::Named(word, arguments)),
        }
    }

    /// What follows a `{`.
    fn object(&mut self) -> Result<Ts, ParseError> {
        if self.eat('[') {
            return self.map();
        }
        let mut keys = Vec::new();
        while !self.eat('}') {
            let docs = self.docs();
            let (name, is_quoted) = match self.next("a key")? {
                Token::Word(name) => (name, false),
                Token::Text(name) => (name, true),
                _ => {
                    self.at -= 1;
                    return Err(self.unexpected("a key"));
                }
            };
            let is_optional = self.eat('?');
            self.expect(':')?;
            keys.push(Key {
                name,
                is_quoted,
                is_optional,
                docs,
                ty: self.union()?,
            });
            if !self.eat(',') {
                self.expect('}')?;
                break;
            }
        }
        Ok(Ts::Object(keys))
    }

    /// What follows the `{ [` of `{ [key in string]: T }`.
    fn map(&mut self) -> Result<Ts, ParseError> {
        self.word("a key's name")?;
        self.expect_word("in")?;
        match self.union()? {
            Ts::String => {}
            other => return Err(ParseError::MapKey(format!("{other:?}"))),
        }
        self.expect(']')?;
        self.eat('?');
        self.expect(':')?;
        let value = self.union()?;
        self.eat(',');
        self.expect('}')?;
        Ok(Ts::Map(Box::new(value)))
    }

    fn docs(&mut self) -> String {
        let mut docs = String::new();
        while let Some(Token::Docs(text)) = self.peek() {
            docs = text.clone();
            self.at += 1;
        }
        docs
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self, expected: &str) -> Result<Token, ParseError> {
        let token = self.peek().cloned();
        match token {
            Some(token) => {
                self.at += 1;
                Ok(token)
            }
            None => Err(self.unexpected(expected)),
        }
    }

    fn eat(&mut self, mark: char) -> bool {
        let is_next = self.peek() == Some(&Token::Mark(mark));
        self.at += usize::from(is_next);
        is_next
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let is_next = matches!(self.peek(), Some(Token::Word(next)) if next == word);
        self.at += usize::from(is_next);
        is_next
    }

    fn expect(&mut self, mark: char) -> Result<(), ParseError> {
        if self.eat(mark) {
            Ok(())
        } else {
            Err(self.unexpected(&format!("'{mark}'")))
        }
    }

    fn expect_word(&mut self, word: &str) -> Result<(), ParseError> {
        if self.eat_word(word) {
            Ok(())
        } else {
            Err(self.unexpected(&format!("'{word}'")))
        }
    }

    fn word(&mut self, expected: &str) -> Result<String, ParseError> {
        match self.next(expected)? {
            Token::Word(word) => Ok(word),
            _ => {
                self.at -= 1;
                Err(self.unexpected(expected))
            }
        }
    }

    fn unexpected(&self, expected: &str) -> ParseError {
        ParseError::Unexpected {
            expected: expected.to_owned(),
            found: self
                .peek()
                .map_or_else(|| "the end of the file".to_owned(), Token::to_string),
        }
    }
}

#[cfg(test)]
#[path = "ts_tests.rs"]
mod tests;
