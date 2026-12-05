//! The `.pex` reader: bytes to a [`Pex`] model.
//!
//! Layout, in file order: magic, header, string table, debug info, user
//! flags, objects. Every name inside the body is a `u16` index into the
//! string table. Skyrim files are big-endian (magic `0xDEC057FA` once read
//! as a little-endian word); every later game is little-endian and says
//! which game it is in the header's `game_id`.
//!
//! Every read goes through [`Reader::take`], which is the only place that
//! touches the buffer, so a truncated or lying file can only produce a
//! `PexError`. Counts are never trusted for allocation: collections grow as
//! elements are actually read.

use crate::model::*;
use crate::opcode::OpCode;
use crate::{string_byte_budget, PexError};

const MAGIC_LE: u32 = 0xFA57_C0DE;
const MAGIC_BE: u32 = 0xDEC0_57FA;

/// `game_id` values written by the little-endian dialects.
const GAME_FALLOUT_76: u16 = 3;
const GAME_STARFIELD: u16 = 4;

/// Property `flags` bit that says an auto-variable name follows.
const PROPERTY_HAS_AUTOVAR_NAME: u8 = property_flag::AUTOVAR;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    big_endian: bool,
    /// The string table; empty until it has been read.
    strings: Vec<String>,
    /// Bytes of string data handed out by [`Reader::name`] so far.
    copied: usize,
    budget: usize,
    kind: ScriptType,
}

/// Decode a whole buffer.
pub(crate) fn read(data: &[u8]) -> Result<Pex, PexError> {
    let mut r = Reader {
        data,
        pos: 0,
        big_endian: false,
        strings: Vec::new(),
        copied: 0,
        budget: string_byte_budget(data.len()),
        kind: ScriptType::Fallout4,
    };
    r.pex()
}

impl<'a> Reader<'a> {
    // ---- primitives -------------------------------------------------

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn eof(&self) -> PexError {
        PexError::UnexpectedEof { offset: self.pos }
    }

    /// Consume `n` bytes. The single bounds check of the reader.
    fn take(&mut self, n: usize) -> Result<&'a [u8], PexError> {
        if n > self.remaining() {
            return Err(self.eof());
        }
        let bytes = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], PexError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, PexError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, PexError> {
        let b = self.array()?;
        Ok(if self.big_endian {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&mut self) -> Result<u32, PexError> {
        let b = self.array()?;
        Ok(if self.big_endian {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }

    fn i32(&mut self) -> Result<i32, PexError> {
        Ok(self.u32()? as i32)
    }

    fn i64(&mut self) -> Result<i64, PexError> {
        let b = self.array()?;
        Ok(if self.big_endian {
            i64::from_be_bytes(b)
        } else {
            i64::from_le_bytes(b)
        })
    }

    /// A length-prefixed inline string (header and string-table entries).
    fn wstring(&mut self) -> Result<String, PexError> {
        let len = usize::from(self.u16()?);
        Ok(decode_text(self.take(len)?))
    }

    /// A `Vec` for `count` elements of at least one byte each; never more
    /// capacity than the rest of the file could possibly fill.
    fn list<T>(&self, count: usize) -> Vec<T> {
        Vec::with_capacity(count.min(self.remaining()))
    }

    // ---- string-table references -----------------------------------

    /// Resolve a string-table index to an owned string, charging its length
    /// against the copy budget (#4317).
    fn resolve(&mut self, index: usize) -> Result<String, PexError> {
        let Some(text) = self.strings.get(index) else {
            return Err(PexError::BadStringIndex {
                index,
                table_len: self.strings.len(),
            });
        };
        let copied = self.copied.saturating_add(text.len());
        if copied > self.budget {
            return Err(PexError::StringBudgetExceeded {
                budget: self.budget,
            });
        }
        self.copied = copied;
        Ok(text.clone())
    }

    /// Read a `u16` string-table reference.
    fn name(&mut self) -> Result<String, PexError> {
        let index = usize::from(self.u16()?);
        self.resolve(index)
    }

    // ---- file structure --------------------------------------------

    fn pex(&mut self) -> Result<Pex, PexError> {
        let header = self.header()?;
        self.string_table()?;
        let debug_info = self.debug_info()?;
        let user_flags = self.user_flags()?;
        let object_count = usize::from(self.u16()?);
        let mut objects = self.list(object_count);
        for _ in 0..object_count {
            objects.push(self.object()?);
        }
        Ok(Pex {
            script_type: self.kind,
            header,
            string_table: std::mem::take(&mut self.strings),
            debug_info,
            user_flags,
            objects,
        })
    }

    fn header(&mut self) -> Result<Header, PexError> {
        // The magic is a little-endian word in both dialects; its value is
        // what tells us the byte order of everything after it.
        let magic = u32::from_le_bytes(self.array()?);
        self.big_endian = match magic {
            MAGIC_LE => false,
            MAGIC_BE => true,
            _ => return Err(PexError::BadMagic { magic }),
        };
        let major_version = self.u8()?;
        let minor_version = self.u8()?;
        let game_id = self.u16()?;
        let compilation_time = self.i64()?;
        let source_file_name = self.wstring()?;
        let user_name = self.wstring()?;
        let computer_name = self.wstring()?;
        self.kind = if self.big_endian {
            ScriptType::Skyrim
        } else {
            match game_id {
                GAME_FALLOUT_76 => ScriptType::Fallout76,
                GAME_STARFIELD => ScriptType::Starfield,
                _ => ScriptType::Fallout4,
            }
        };
        Ok(Header {
            major_version,
            minor_version,
            game_id,
            compilation_time,
            source_file_name,
            user_name,
            computer_name,
        })
    }

    fn string_table(&mut self) -> Result<(), PexError> {
        let count = usize::from(self.u16()?);
        let mut table = self.list(count);
        for _ in 0..count {
            table.push(self.wstring()?);
        }
        self.strings = table;
        Ok(())
    }

    fn debug_info(&mut self) -> Result<DebugInfo, PexError> {
        if self.u8()? == 0 {
            return Ok(DebugInfo::default());
        }
        let modification_time = self.i64()?;
        let count = usize::from(self.u16()?);
        let mut function_infos = self.list(count);
        for _ in 0..count {
            let object_name = self.name()?;
            let state_name = self.name()?;
            let function_name = self.name()?;
            let function_type = match self.u8()? {
                0 => Some(FunctionType::Method),
                1 => Some(FunctionType::Getter),
                2 => Some(FunctionType::Setter),
                _ => None,
            };
            let line_count = usize::from(self.u16()?);
            let mut line_numbers = self.list(line_count);
            for _ in 0..line_count {
                line_numbers.push(self.u16()?);
            }
            function_infos.push(FunctionInfo {
                object_name,
                state_name,
                function_name,
                function_type,
                line_numbers,
            });
        }
        if !self.kind.is_skyrim() {
            self.skip_property_groups()?;
            self.skip_struct_orders()?;
        }
        Ok(DebugInfo {
            present: true,
            modification_time,
            function_infos,
        })
    }

    /// Debug-info property groups: object, group name, doc string, user
    /// flags, then the names of the member properties. The model has no
    /// place for them, so they are read to stay in step and dropped.
    fn skip_property_groups(&mut self) -> Result<(), PexError> {
        let count = self.u16()?;
        for _ in 0..count {
            self.take(3 * 2)?; // object, group, doc
            self.take(4)?; // user flags
            let names = usize::from(self.u16()?);
            self.take(names * 2)?;
        }
        Ok(())
    }

    /// Debug-info struct orders: object, struct name, then the member names
    /// in declaration order. Dropped like the property groups.
    fn skip_struct_orders(&mut self) -> Result<(), PexError> {
        let count = self.u16()?;
        for _ in 0..count {
            self.take(2 * 2)?; // object, struct
            let names = usize::from(self.u16()?);
            self.take(names * 2)?;
        }
        Ok(())
    }

    fn user_flags(&mut self) -> Result<Vec<UserFlag>, PexError> {
        let count = usize::from(self.u16()?);
        let mut flags = self.list(count);
        for _ in 0..count {
            let name = self.name()?;
            let flag_index = self.u8()?;
            flags.push(UserFlag { name, flag_index });
        }
        Ok(flags)
    }

    fn object(&mut self) -> Result<Object, PexError> {
        let name = self.name()?;
        let _size = self.u32()?;
        let parent_class_name = self.name()?;
        let doc_string = self.name()?;
        let has_extras = !self.kind.is_skyrim();
        let const_flag = if has_extras { self.u8()? } else { 0 };
        let user_flags = self.u32()?;
        let auto_state_name = self.name()?;

        let mut struct_infos = Vec::new();
        if has_extras {
            let count = usize::from(self.u16()?);
            struct_infos = self.list(count);
            for _ in 0..count {
                struct_infos.push(self.struct_info()?);
            }
        }

        let count = usize::from(self.u16()?);
        let mut variables = self.list(count);
        for _ in 0..count {
            variables.push(self.variable()?);
        }

        let mut guards = Vec::new();
        if self.kind == ScriptType::Starfield {
            let count = usize::from(self.u16()?);
            guards = self.list(count);
            for _ in 0..count {
                guards.push(Guard { name: self.name()? });
            }
        }

        let count = usize::from(self.u16()?);
        let mut properties = self.list(count);
        for _ in 0..count {
            properties.push(self.property()?);
        }

        let count = usize::from(self.u16()?);
        let mut states = self.list(count);
        for _ in 0..count {
            states.push(self.state()?);
        }

        Ok(Object {
            name,
            parent_class_name,
            doc_string,
            const_flag,
            user_flags,
            auto_state_name,
            struct_infos,
            variables,
            guards,
            properties,
            states,
        })
    }

    fn struct_info(&mut self) -> Result<StructInfo, PexError> {
        let name = self.name()?;
        let count = usize::from(self.u16()?);
        let mut members = self.list(count);
        for _ in 0..count {
            let name = self.name()?;
            let type_name = self.name()?;
            let user_flags = self.u32()?;
            let value = self.value()?;
            let const_flag = self.u8()?;
            let doc_string = self.name()?;
            members.push(StructMember {
                name,
                type_name,
                user_flags,
                value,
                const_flag,
                doc_string,
            });
        }
        Ok(StructInfo { name, members })
    }

    fn variable(&mut self) -> Result<Variable, PexError> {
        let name = self.name()?;
        let type_name = self.name()?;
        let user_flags = self.u32()?;
        let default_value = self.value()?;
        let const_flag = if self.kind.is_skyrim() { 0 } else { self.u8()? };
        Ok(Variable {
            name,
            type_name,
            user_flags,
            default_value,
            const_flag,
        })
    }

    fn property(&mut self) -> Result<Property, PexError> {
        let name = self.name()?;
        let type_name = self.name()?;
        let doc_string = self.name()?;
        let user_flags = self.u32()?;
        let flags = self.u8()?;
        let auto_var_name = if flags & PROPERTY_HAS_AUTOVAR_NAME != 0 {
            Some(self.name()?)
        } else {
            None
        };
        // A body follows for each accessor that is not generated from the
        // auto variable.
        let read_function =
            if flags & (property_flag::READ | property_flag::AUTOVAR) == property_flag::READ {
                Some(self.function(String::new())?)
            } else {
                None
            };
        let write_function =
            if flags & (property_flag::WRITE | property_flag::AUTOVAR) == property_flag::WRITE {
                Some(self.function(String::new())?)
            } else {
                None
            };
        Ok(Property {
            name,
            type_name,
            doc_string,
            user_flags,
            flags,
            auto_var_name,
            read_function,
            write_function,
        })
    }

    fn state(&mut self) -> Result<State, PexError> {
        let name = self.name()?;
        let count = usize::from(self.u16()?);
        let mut functions = self.list(count);
        for _ in 0..count {
            let function_name = self.name()?;
            functions.push(self.function(function_name)?);
        }
        Ok(State { name, functions })
    }

    /// A function body. Its name lives with the caller (a state entry names
    /// it; a property accessor has none).
    fn function(&mut self, name: String) -> Result<Function, PexError> {
        let return_type_name = self.name()?;
        let doc_string = self.name()?;
        let user_flags = self.u32()?;
        let flags = self.u8()?;
        let params = self.typed_names()?;
        let locals = self.typed_names()?;
        let count = usize::from(self.u16()?);
        let mut instructions = self.list(count);
        for _ in 0..count {
            instructions.push(self.instruction()?);
        }
        Ok(Function {
            name,
            return_type_name,
            doc_string,
            user_flags,
            flags,
            params,
            locals,
            instructions,
        })
    }

    fn typed_names(&mut self) -> Result<Vec<TypedName>, PexError> {
        let count = usize::from(self.u16()?);
        let mut out = self.list(count);
        for _ in 0..count {
            let name = self.name()?;
            let type_name = self.name()?;
            out.push(TypedName { name, type_name });
        }
        Ok(out)
    }

    fn instruction(&mut self) -> Result<Instruction, PexError> {
        let byte = self.u8()?;
        let op = OpCode::from_u8(byte).ok_or(PexError::BadOpcode { byte })?;
        let fixed = op.arg_count();
        let mut args = Vec::with_capacity(fixed);
        for _ in 0..fixed {
            args.push(self.value()?);
        }
        let mut var_args = Vec::new();
        if op.has_varargs() {
            let count = match self.value()? {
                Value::Integer(n) if n >= 0 => n as usize,
                _ => return Err(PexError::BadVarArgCount),
            };
            var_args = self.list(count);
            for _ in 0..count {
                var_args.push(self.value()?);
            }
        }
        Ok(Instruction { op, args, var_args })
    }

    /// A tagged value: `0` none, `1` identifier, `2` string, `3` integer,
    /// `4` float, `5` bool.
    fn value(&mut self) -> Result<Value, PexError> {
        let ty = self.u8()?;
        Ok(match ty {
            0 => Value::None,
            1 => Value::Identifier(self.name()?),
            2 => Value::Str(self.name()?),
            3 => Value::Integer(self.i32()?),
            4 => Value::Float(f32::from_bits(self.u32()?)),
            5 => Value::Bool(self.u8()? != 0),
            _ => return Err(PexError::BadValueType { ty }),
        })
    }
}

/// Text in a `.pex` is ASCII in practice; anything else is kept as far as it
/// is valid UTF-8 and replaced beyond that.
fn decode_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
