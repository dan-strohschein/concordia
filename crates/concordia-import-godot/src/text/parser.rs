//! The recursive-descent parser over the lexer's tokens.

use base64::Engine as _;

use super::lexer::{Lexer, LineItem, Token};
use super::{
    GodotVariant, ParseError, ParseErrorKind, Property, ResourceRef, Section, Span, Tag,
    TextDocument, TypeSpec,
};

/// How deep arrays, dictionaries and objects may nest.
pub const MAX_DEPTH: usize = 128;

/// Parses one value that makes up the whole of `src`.
pub fn parse_variant(src: &str) -> Result<GodotVariant, ParseError> {
    let mut parser = Parser::new(src);
    let value = parser.value()?;
    let (token, span) = parser.next()?;
    if token == Token::Eof {
        Ok(value)
    } else {
        Err(expected("end of input", &token, span))
    }
}

/// Parses a whole Godot text file into its sections.
pub fn parse_document(src: &str) -> Result<TextDocument, ParseError> {
    let mut parser = Parser::new(src);
    let mut doc = TextDocument::default();
    let mut current: Option<Section> = None;
    loop {
        match parser.lexer.line_item()? {
            LineItem::Eof => break,
            LineItem::Section(open) => {
                doc.sections.extend(current.take());
                current = Some(parser.section(open)?);
            }
            LineItem::Key(key, key_span) => {
                let property = parser.property_value(key, key_span)?;
                match current.as_mut() {
                    Some(section) => {
                        section.span = section.span.to(property.span);
                        section.properties.push(property);
                    }
                    None => doc.preamble.push(property),
                }
            }
        }
    }
    doc.sections.extend(current);
    Ok(doc)
}

fn expected(what: &'static str, found: &Token, span: Span) -> ParseError {
    ParseError::new(
        ParseErrorKind::Expected {
            expected: what,
            found: found.describe(),
        },
        span,
    )
}

/// Number of components of each fixed-size math constructor.
fn math_arity(name: &str) -> Option<(&'static str, usize, bool)> {
    Some(match name {
        "Vector2" => ("Vector2", 2, false),
        "Vector2i" => ("Vector2i", 2, true),
        "Vector3" => ("Vector3", 3, false),
        "Vector3i" => ("Vector3i", 3, true),
        "Vector4" => ("Vector4", 4, false),
        "Vector4i" => ("Vector4i", 4, true),
        "Rect2" => ("Rect2", 4, false),
        "Rect2i" => ("Rect2i", 4, true),
        "Plane" => ("Plane", 4, false),
        "Quaternion" => ("Quaternion", 4, false),
        "AABB" => ("AABB", 6, false),
        "Basis" => ("Basis", 9, false),
        "Transform2D" => ("Transform2D", 6, false),
        "Transform3D" => ("Transform3D", 12, false),
        "Projection" => ("Projection", 16, false),
        "Color" => ("Color", 4, false),
        _ => return None,
    })
}

/// A parsed number with the span it came from.
#[derive(Clone, Copy)]
enum Num {
    Int(i64),
    Float(f64),
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    peeked: Option<(Token, Span)>,
    depth: usize,
    /// The end of the last token taken.
    last_end: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            lexer: Lexer::new(src),
            peeked: None,
            depth: 0,
            last_end: 0,
        }
    }

    fn next(&mut self) -> Result<(Token, Span), ParseError> {
        let taken = match self.peeked.take() {
            Some(t) => t,
            None => self.lexer.next_token()?,
        };
        self.last_end = taken.1.end;
        Ok(taken)
    }

    fn peek(&mut self) -> Result<&Token, ParseError> {
        if self.peeked.is_none() {
            self.peeked = Some(self.lexer.next_token()?);
        }
        Ok(&self.peeked.as_ref().expect("just filled").0)
    }

    fn expect(&mut self, want: &Token, what: &'static str) -> Result<Span, ParseError> {
        let (token, span) = self.next()?;
        if &token == want {
            Ok(span)
        } else {
            Err(expected(what, &token, span))
        }
    }

    fn section(&mut self, open: Span) -> Result<Section, ParseError> {
        let (name, _) = self.lexer.tag_name()?;
        let mut attributes = Vec::new();
        let close = loop {
            if self.lexer.next_is(']') {
                let (_, span) = self.next()?;
                break span;
            }
            let (token, span) = self.next()?;
            let Token::Ident(key) = token else {
                return Err(expected("an attribute name or ']'", &token, span));
            };
            self.expect(&Token::Equal, "'=' after an attribute name")?;
            attributes.push(self.property_value(key, span)?);
        };
        let span = open.to(close);
        Ok(Section {
            tag: Tag {
                name,
                attributes,
                span,
            },
            properties: Vec::new(),
            span,
        })
    }

    fn property_value(&mut self, key: String, key_span: Span) -> Result<Property, ParseError> {
        let value = self.value()?;
        let end = self.last_end;
        Ok(Property {
            key,
            value,
            span: Span::new(key_span.start, end),
        })
    }

    fn enter(&mut self, span: Span) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            Err(ParseError::new(ParseErrorKind::TooDeep(MAX_DEPTH), span))
        } else {
            Ok(())
        }
    }

    fn leave(&mut self) {
        debug_assert!(self.depth > 0);
        self.depth -= 1;
    }

    fn value(&mut self) -> Result<GodotVariant, ParseError> {
        let (token, span) = self.next()?;
        self.value_from(token, span)
    }

    fn value_from(&mut self, token: Token, span: Span) -> Result<GodotVariant, ParseError> {
        match token {
            Token::Str(s) => Ok(GodotVariant::String(s)),
            Token::StringName(s) => Ok(GodotVariant::StringName(s)),
            Token::NodePathLit(s) => Ok(GodotVariant::NodePath(s)),
            Token::Number(text) => Ok(match number(&text, span)? {
                Num::Int(i) => GodotVariant::Int(i),
                Num::Float(f) => GodotVariant::Float(f),
            }),
            Token::LBracket => self.nested(span, |p| p.array_body(span).map(GodotVariant::Array)),
            Token::LBrace => self.nested(span, |p| {
                p.dictionary_body(span).map(GodotVariant::Dictionary)
            }),
            Token::Ident(name) => self.identifier(name, span),
            other => Err(expected("a value", &other, span)),
        }
    }

    fn nested<T>(
        &mut self,
        span: Span,
        body: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        self.enter(span)?;
        let result = body(self);
        self.leave();
        result
    }

    /// Items up to `]`, after the `[`.
    fn array_body(&mut self, open: Span) -> Result<Vec<GodotVariant>, ParseError> {
        let mut items = Vec::new();
        loop {
            let (token, span) = self.next()?;
            match token {
                Token::RBracket => return Ok(items),
                Token::Eof => return Err(expected("']'", &token, open.to(span))),
                token => items.push(self.value_from(token, span)?),
            }
            let (sep, span) = self.next()?;
            match sep {
                Token::Comma => {}
                Token::RBracket => return Ok(items),
                other => return Err(expected("',' or ']'", &other, span)),
            }
        }
    }

    /// Entries up to `}`, after the `{`.
    fn dictionary_body(
        &mut self,
        open: Span,
    ) -> Result<Vec<(GodotVariant, GodotVariant)>, ParseError> {
        let mut entries = Vec::new();
        loop {
            let (token, span) = self.next()?;
            let key = match token {
                Token::RBrace => return Ok(entries),
                Token::Eof => return Err(expected("'}'", &token, open.to(span))),
                token => self.value_from(token, span)?,
            };
            self.expect(&Token::Colon, "':' after a dictionary key")?;
            entries.push((key, self.value()?));
            let (sep, span) = self.next()?;
            match sep {
                Token::Comma => {}
                Token::RBrace => return Ok(entries),
                other => return Err(expected("',' or '}'", &other, span)),
            }
        }
    }

    fn identifier(&mut self, name: String, span: Span) -> Result<GodotVariant, ParseError> {
        if let Some(value) = keyword(&name) {
            return Ok(value);
        }
        match name.as_str() {
            "Array" if self.peek()? == &Token::LBracket => self.typed_array(span),
            "Dictionary" if self.peek()? == &Token::LBracket => self.typed_dictionary(span),
            _ => {
                self.expect(&Token::LParen, "'(' after a constructor name")
                    .map_err(|_| {
                        ParseError::new(ParseErrorKind::UnknownIdentifier(name.clone()), span)
                    })?;
                self.constructor(&name, span)
            }
        }
    }

    fn constructor(&mut self, name: &str, start: Span) -> Result<GodotVariant, ParseError> {
        if let Some((static_name, arity, int)) = math_arity(name) {
            let (nums, span) = self.numbers(start)?;
            return math(static_name, arity, int, &nums, span);
        }
        match name {
            "NodePath" => self
                .string_arg(start)
                .map(|(s, _)| GodotVariant::NodePath(s)),
            "ExtResource" => self
                .string_arg(start)
                .map(|(s, _)| GodotVariant::Resource(ResourceRef::External(s))),
            "SubResource" => self
                .string_arg(start)
                .map(|(s, _)| GodotVariant::Resource(ResourceRef::Internal(s))),
            "RID" => self.empty_args(start).map(|()| GodotVariant::Rid),
            "Callable" => self.empty_args(start).map(|()| GodotVariant::Callable),
            "Signal" => self.empty_args(start).map(|()| GodotVariant::Signal),
            "Object" => self.nested(start, |p| p.object(start)),
            "PackedStringArray" => self.strings(start).map(GodotVariant::PackedStringArray),
            "PackedByteArray" => self.byte_array(start),
            _ if name.starts_with("Packed") => self.packed_numbers(name, start),
            _ => Err(ParseError::new(
                ParseErrorKind::UnknownIdentifier(name.to_owned()),
                start,
            )),
        }
    }

    fn empty_args(&mut self, start: Span) -> Result<(), ParseError> {
        let close = self.expect(&Token::RParen, "')'")?;
        let _ = start.to(close);
        Ok(())
    }

    fn string_arg(&mut self, start: Span) -> Result<(String, Span), ParseError> {
        let (token, span) = self.next()?;
        let Token::Str(s) = token else {
            return Err(expected("a string argument", &token, span));
        };
        let close = self.expect(&Token::RParen, "')'")?;
        Ok((s, start.to(close)))
    }

    /// Comma-separated numbers up to `)`, with the constructor's whole span.
    fn numbers(&mut self, start: Span) -> Result<(Vec<(Num, Span)>, Span), ParseError> {
        let mut nums = Vec::new();
        loop {
            let (token, span) = self.next()?;
            let num = match token {
                Token::RParen if nums.is_empty() => return Ok((nums, start.to(span))),
                Token::Number(text) => component(&text, span)?,
                Token::Ident(word) => match keyword(&word) {
                    Some(GodotVariant::Float(f)) => Num::Float(f),
                    _ => return Err(expected("a number", &Token::Ident(word), span)),
                },
                other => return Err(expected("a number", &other, span)),
            };
            nums.push((num, span));
            let (sep, span) = self.next()?;
            match sep {
                Token::Comma => {}
                Token::RParen => return Ok((nums, start.to(span))),
                other => return Err(expected("',' or ')'", &other, span)),
            }
        }
    }

    fn strings(&mut self, start: Span) -> Result<Vec<String>, ParseError> {
        let mut items = Vec::new();
        loop {
            let (token, span) = self.next()?;
            match token {
                Token::RParen if items.is_empty() => return Ok(items),
                Token::Str(s) => items.push(s),
                other => return Err(expected("a string", &other, start.to(span))),
            }
            let (sep, span) = self.next()?;
            match sep {
                Token::Comma => {}
                Token::RParen => return Ok(items),
                other => return Err(expected("',' or ')'", &other, span)),
            }
        }
    }

    fn byte_array(&mut self, start: Span) -> Result<GodotVariant, ParseError> {
        if let Token::Str(_) = self.peek()? {
            let (text, span) = self.string_arg(start)?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(text.as_bytes())
                .map_err(|e| ParseError::new(ParseErrorKind::InvalidBase64(e.to_string()), span))?;
            return Ok(GodotVariant::PackedByteArray(bytes));
        }
        let (nums, _) = self.numbers(start)?;
        let bytes = nums
            .iter()
            .map(|(n, span)| int_in::<u8>(*n, *span))
            .collect::<Result<_, _>>()?;
        Ok(GodotVariant::PackedByteArray(bytes))
    }

    fn packed_numbers(&mut self, name: &str, start: Span) -> Result<GodotVariant, ParseError> {
        let (nums, span) = self.numbers(start)?;
        packed(name, &nums, span)
    }

    fn type_spec(&mut self) -> Result<TypeSpec, ParseError> {
        let (token, span) = self.next()?;
        let Token::Ident(name) = token else {
            return Err(expected("a type name", &token, span));
        };
        match name.as_str() {
            "ExtResource" | "SubResource" => {
                self.expect(&Token::LParen, "'('")?;
                let (id, _) = self.string_arg(span)?;
                Ok(TypeSpec::Script(if name == "ExtResource" {
                    ResourceRef::External(id)
                } else {
                    ResourceRef::Internal(id)
                }))
            }
            _ => Ok(TypeSpec::Named(name)),
        }
    }

    fn typed_array(&mut self, start: Span) -> Result<GodotVariant, ParseError> {
        self.expect(&Token::LBracket, "'['")?;
        let element = self.type_spec()?;
        self.expect(&Token::RBracket, "']' after the element type")?;
        self.expect(&Token::LParen, "'(' after Array[T]")?;
        let open = self.expect(&Token::LBracket, "'[' inside Array[T](...)")?;
        let items = self.nested(start, |p| p.array_body(open))?;
        self.expect(&Token::RParen, "')' closing Array[T](...)")?;
        Ok(GodotVariant::TypedArray { element, items })
    }

    fn typed_dictionary(&mut self, start: Span) -> Result<GodotVariant, ParseError> {
        self.expect(&Token::LBracket, "'['")?;
        let key = self.type_spec()?;
        self.expect(&Token::Comma, "',' between the key and value types")?;
        let value = self.type_spec()?;
        self.expect(&Token::RBracket, "']' after the value type")?;
        self.expect(&Token::LParen, "'(' after Dictionary[K, V]")?;
        let open = self.expect(&Token::LBrace, "'{' inside Dictionary[K, V](...)")?;
        let entries = self.nested(start, |p| p.dictionary_body(open))?;
        self.expect(&Token::RParen, "')' closing Dictionary[K, V](...)")?;
        Ok(GodotVariant::TypedDictionary {
            key,
            value,
            entries,
        })
    }

    /// `Object(Class, "key": value, ...)`, after the `(`.
    fn object(&mut self, start: Span) -> Result<GodotVariant, ParseError> {
        let (token, span) = self.next()?;
        let Token::Ident(class) = token else {
            return Err(expected("a class name", &token, span));
        };
        let mut properties = Vec::new();
        loop {
            let (sep, span) = self.next()?;
            match sep {
                Token::RParen => return Ok(GodotVariant::Object { class, properties }),
                Token::Comma => {}
                other => return Err(expected("',' or ')'", &other, start.to(span))),
            }
            let (token, span) = self.next()?;
            let Token::Str(key) = token else {
                return Err(expected("a quoted property name", &token, span));
            };
            self.expect(&Token::Colon, "':' after a property name")?;
            properties.push((key, self.value()?));
        }
    }
}

/// The constant an identifier names, if it is a keyword.
fn keyword(name: &str) -> Option<GodotVariant> {
    Some(match name {
        "null" | "nil" => GodotVariant::Nil,
        "true" => GodotVariant::Bool(true),
        "false" => GodotVariant::Bool(false),
        "inf" => GodotVariant::Float(f64::INFINITY),
        "-inf" | "inf_neg" => GodotVariant::Float(f64::NEG_INFINITY),
        "nan" => GodotVariant::Float(f64::NAN),
        _ => return None,
    })
}

/// A number token's value: an int unless it has a `.` or an exponent.
fn number(text: &str, span: Span) -> Result<Num, ParseError> {
    let invalid = || ParseError::new(ParseErrorKind::InvalidNumber(text.to_owned()), span);
    let is_float = text.contains(['.', 'e', 'E']);
    let valid_chars = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if !valid_chars {
        return Err(invalid());
    }
    if is_float {
        text.parse::<f64>().map(Num::Float).map_err(|_| invalid())
    } else {
        text.parse::<i64>().map(Num::Int).map_err(|_| invalid())
    }
}

/// A number inside a constructor, where `-0` keeps its sign as a float.
fn component(text: &str, span: Span) -> Result<Num, ParseError> {
    match number(text, span)? {
        Num::Int(0) if text.starts_with('-') => Ok(Num::Float(-0.0)),
        n => Ok(n),
    }
}

/// `n` as an integer type `T`, rejecting floats and out-of-range values.
fn int_in<T: TryFrom<i64>>(n: Num, span: Span) -> Result<T, ParseError> {
    let text = |n: Num| match n {
        Num::Int(i) => i.to_string(),
        Num::Float(f) => f.to_string(),
    };
    match n {
        Num::Int(i) => T::try_from(i).map_err(|_| ParseErrorKind::InvalidNumber(text(n))),
        // `-0`, which `component` reads as a float.
        Num::Float(0.0) => T::try_from(0).map_err(|_| ParseErrorKind::InvalidNumber(text(n))),
        Num::Float(_) => Err(ParseErrorKind::InvalidNumber(text(n))),
    }
    .map_err(|kind| ParseError::new(kind, span))
}

#[allow(clippy::cast_precision_loss)]
fn as_f64(n: Num) -> f64 {
    match n {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    }
}

/// `as_f64` for f32 arrays, parsing from the float's own value.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn as_f32(n: Num) -> f32 {
    match n {
        Num::Int(i) => i as f32,
        Num::Float(f) => f as f32,
    }
}

fn wrong_arity(name: &'static str, expected: usize, found: usize, span: Span) -> ParseError {
    ParseError::new(
        ParseErrorKind::WrongArity {
            name,
            expected,
            found,
        },
        span,
    )
}

fn floats<const N: usize>(nums: &[(Num, Span)]) -> [f64; N] {
    debug_assert_eq!(nums.len(), N);
    std::array::from_fn(|i| as_f64(nums[i].0))
}

fn int32s<const N: usize>(nums: &[(Num, Span)]) -> Result<[i32; N], ParseError> {
    debug_assert_eq!(nums.len(), N);
    let mut out = [0; N];
    for (slot, (n, span)) in out.iter_mut().zip(nums) {
        *slot = int_in(*n, *span)?;
    }
    Ok(out)
}

fn math(
    name: &'static str,
    arity: usize,
    int: bool,
    nums: &[(Num, Span)],
    span: Span,
) -> Result<GodotVariant, ParseError> {
    use GodotVariant as V;
    if nums.len() != arity {
        return Err(wrong_arity(name, arity, nums.len(), span));
    }
    if int {
        return Ok(match arity {
            2 => V::Vector2i(int32s(nums)?),
            3 => V::Vector3i(int32s(nums)?),
            _ if name == "Rect2i" => V::Rect2i(int32s(nums)?),
            _ => V::Vector4i(int32s(nums)?),
        });
    }
    Ok(match name {
        "Vector2" => V::Vector2(floats(nums)),
        "Vector3" => V::Vector3(floats(nums)),
        "Vector4" => V::Vector4(floats(nums)),
        "Rect2" => V::Rect2(floats(nums)),
        "Plane" => V::Plane(floats(nums)),
        "Quaternion" => V::Quaternion(floats(nums)),
        "AABB" => V::Aabb(floats(nums)),
        "Basis" => V::Basis(floats(nums)),
        "Transform2D" => V::Transform2D(floats(nums)),
        "Transform3D" => V::Transform3D(floats(nums)),
        "Projection" => V::Projection(floats(nums)),
        _ => V::Color(floats(nums)),
    })
}

/// Chunks `nums` into `N`-component vectors.
fn vectors<const N: usize>(
    name: &'static str,
    nums: &[(Num, Span)],
    span: Span,
) -> Result<Vec<[f64; N]>, ParseError> {
    if !nums.len().is_multiple_of(N) {
        return Err(wrong_arity(name, N, nums.len(), span));
    }
    Ok(nums
        .as_chunks::<N>()
        .0
        .iter()
        .map(|c| floats::<N>(c))
        .collect())
}

fn packed(name: &str, nums: &[(Num, Span)], span: Span) -> Result<GodotVariant, ParseError> {
    use GodotVariant as V;
    Ok(match name {
        "PackedInt32Array" => V::PackedInt32Array(
            nums.iter()
                .map(|(n, s)| int_in(*n, *s))
                .collect::<Result<_, _>>()?,
        ),
        "PackedInt64Array" => V::PackedInt64Array(
            nums.iter()
                .map(|(n, s)| int_in(*n, *s))
                .collect::<Result<_, _>>()?,
        ),
        "PackedFloat32Array" => {
            V::PackedFloat32Array(nums.iter().map(|(n, _)| as_f32(*n)).collect())
        }
        "PackedFloat64Array" => {
            V::PackedFloat64Array(nums.iter().map(|(n, _)| as_f64(*n)).collect())
        }
        "PackedVector2Array" => V::PackedVector2Array(vectors("PackedVector2Array", nums, span)?),
        "PackedVector3Array" => V::PackedVector3Array(vectors("PackedVector3Array", nums, span)?),
        "PackedVector4Array" => V::PackedVector4Array(vectors("PackedVector4Array", nums, span)?),
        "PackedColorArray" => V::PackedColorArray(vectors("PackedColorArray", nums, span)?),
        other => {
            return Err(ParseError::new(
                ParseErrorKind::UnknownIdentifier(other.to_owned()),
                span,
            ));
        }
    })
}
