//! The decoded `.pex` data model. The types, field order and derives are
//! public API: other crates use them, and `examples/pex_golden.rs` compares
//! their `{:#?}` output.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptType {
    Skyrim,
    Fallout4,
    Fallout76,
    Starfield,
}

impl ScriptType {
    pub fn is_skyrim(self) -> bool {
        self == ScriptType::Skyrim
    }
}
#[derive(Debug, Clone, Default)]
pub struct Header {
    pub major_version: u8,
    pub minor_version: u8,
    pub game_id: u16,
    pub compilation_time: i64,
    pub source_file_name: String,
    pub user_name: String,
    pub computer_name: String,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    None,
    Identifier(String),
    Str(String),
    Integer(i32),
    Float(f32),
    Bool(bool),
}

impl Value {
    pub fn as_identifier(&self) -> Option<&str> {
        match self {
            Value::Identifier(name) => Some(name),
            _ => None,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Value::None)
    }
}
#[derive(Debug, Clone)]
pub struct TypedName {
    pub name: String,
    pub type_name: String,
}
#[derive(Debug, Clone)]
pub struct Instruction {
    pub op: super::opcode::OpCode,
    pub args: Vec<Value>,
    pub var_args: Vec<Value>,
}
#[derive(Debug, Clone, Default)]
pub struct Function {
    pub name: String,
    pub return_type_name: String,
    pub doc_string: String,
    pub user_flags: u32,
    pub flags: u8,
    pub params: Vec<TypedName>,
    pub locals: Vec<TypedName>,
    pub instructions: Vec<Instruction>,
}

impl Function {
    /// Bit 0 of `flags`.
    pub fn is_global(&self) -> bool {
        self.flags & 0x01 != 0
    }
    /// Bit 1 of `flags`.
    pub fn is_native(&self) -> bool {
        self.flags & 0x02 != 0
    }
}
pub mod property_flag {
    pub const READ: u8 = 0x01;
    pub const WRITE: u8 = 0x02;
    pub const AUTOVAR: u8 = 0x04;
}
#[derive(Debug, Clone, Default)]
pub struct Property {
    pub name: String,
    pub type_name: String,
    pub doc_string: String,
    pub user_flags: u32,
    pub flags: u8,
    pub auto_var_name: Option<String>,
    pub read_function: Option<Function>,
    pub write_function: Option<Function>,
}

impl Property {
    pub fn is_readable(&self) -> bool {
        self.flags & property_flag::READ != 0
    }
    pub fn is_writable(&self) -> bool {
        self.flags & property_flag::WRITE != 0
    }
    pub fn has_auto_var(&self) -> bool {
        self.flags & property_flag::AUTOVAR != 0
    }
}
#[derive(Debug, Clone, Default)]
pub struct State {
    pub name: String,
    pub functions: Vec<Function>,
}
#[derive(Debug, Clone, Default)]
pub struct Variable {
    pub name: String,
    pub type_name: String,
    pub user_flags: u32,
    pub default_value: Value,
    pub const_flag: u8,
}
#[derive(Debug, Clone, Default)]
pub struct StructMember {
    pub name: String,
    pub type_name: String,
    pub user_flags: u32,
    pub value: Value,
    pub const_flag: u8,
    pub doc_string: String,
}
#[derive(Debug, Clone, Default)]
pub struct StructInfo {
    pub name: String,
    pub members: Vec<StructMember>,
}
#[derive(Debug, Clone, Default)]
pub struct Guard {
    pub name: String,
}
#[derive(Debug, Clone, Default)]
pub struct Object {
    pub name: String,
    pub parent_class_name: String,
    pub doc_string: String,
    pub const_flag: u8,
    pub user_flags: u32,
    pub auto_state_name: String,
    pub struct_infos: Vec<StructInfo>,
    pub variables: Vec<Variable>,
    pub guards: Vec<Guard>,
    pub properties: Vec<Property>,
    pub states: Vec<State>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionType {
    Method,
    Getter,
    Setter,
}
#[derive(Debug, Clone, Default)]
pub struct FunctionInfo {
    pub object_name: String,
    pub state_name: String,
    pub function_name: String,
    pub function_type: Option<FunctionType>,
    pub line_numbers: Vec<u16>,
}
#[derive(Debug, Clone, Default)]
pub struct DebugInfo {
    pub present: bool,
    pub modification_time: i64,
    pub function_infos: Vec<FunctionInfo>,
}
#[derive(Debug, Clone, Default)]
pub struct UserFlag {
    pub name: String,
    pub flag_index: u8,
}
#[derive(Debug, Clone)]
pub struct Pex {
    pub script_type: ScriptType,
    pub header: Header,
    pub string_table: Vec<String>,
    pub debug_info: DebugInfo,
    pub user_flags: Vec<UserFlag>,
    pub objects: Vec<Object>,
}

impl Pex {
    /// The first object in the file (the script itself).
    pub fn main_object(&self) -> Option<&Object> {
        self.objects.first()
    }
}
