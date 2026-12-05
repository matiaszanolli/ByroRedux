//! Papyrus type names as stored in a `.pex` → syntax-tree types.

use byroredux_papyrus::ast::{Identifier, Type};

/// Parse a type name. Papyrus has no nested arrays, so only the outermost
/// `[]` is read as an array marker; anything left over is an object name.
pub(super) fn parse_type(name: &str) -> Type {
    match name.strip_suffix("[]") {
        Some(inner) => Type::Array(Box::new(scalar(inner))),
        None => scalar(name),
    }
}

fn scalar(name: &str) -> Type {
    if name.eq_ignore_ascii_case("int") {
        Type::Int
    } else if name.eq_ignore_ascii_case("float") {
        Type::Float
    } else if name.eq_ignore_ascii_case("bool") {
        Type::Bool
    } else if name.eq_ignore_ascii_case("string") {
        Type::String
    } else if name.eq_ignore_ascii_case("var") {
        Type::Var
    } else {
        Type::Object(Identifier::new(name))
    }
}

/// Whether a function's declared return type is "no value".
pub(super) fn is_void(type_name: &str) -> bool {
    type_name.is_empty() || type_name.eq_ignore_ascii_case("none")
}
