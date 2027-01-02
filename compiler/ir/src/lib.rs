//! VELO Intermediate Representation (VELO IR v0.1), deterministic AST->IR lowering,
//! and mandatory invariant verifier (VELO-SPEC-005).

use std::collections::{HashMap, HashSet};
use std::fmt;
use velo_ast as ast;
use velo_resolve::{Resolution, SymbolId};
use velo_rt_abi::AbiStatus;
use velo_rt_decimal::{Decimal, DecimalError, RoundingMode};
use velo_semantic::CheckedProgram;
use velo_span::Span;
use velo_types::{IntType, MethodReceiver, Type};

pub const VELO_IR_VERSION: (u16, u16, u16) = (0, 4, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FuncId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExternFuncId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StructId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EnumId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringId(pub u32);

/// First-class VELO IR types (decimals and financial types are never erased to floats).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IrType {
    Unit,
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Decimal,
    DecimalFixed { precision: u8, scale: u8 },
    F64,
    String,
    Money(String),
    DynamicMoney,
    Rate { from: String, to: String },
    RoundingMode,
    DecimalError,
    Error,
    Result(Box<IrType>, Box<IrType>),
    Option(Box<IrType>),
    Vec(Box<IrType>),
    Box(Box<IrType>),
    HashMap(Box<IrType>, Box<IrType>),
    CancelToken,
    Slice(Box<IrType>),
    MutSlice(Box<IrType>),
    RawPtr {
        mutable: bool,
        inner: Box<IrType>,
    },
    Arena,
    Fn {
        params: Vec<IrType>,
        return_type: Box<IrType>,
    },
    /// Opaque environment pointer used strictly as parameter 0 of synthesized closure/thunk functions.
    OpaquePtr,
    Struct(StructId),
    Enum(EnumId),
    Tuple(Vec<IrType>),
    Ref {
        mutable: bool,
        inner: Box<IrType>,
    },
}

/// Nominal struct layout definition registered in [`IrModule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrStructDef {
    pub id: StructId,
    pub name: String,
    pub fields: Vec<(String, IrType)>,
    pub is_repr_c: bool,
}

/// Variant definition inside an [`IrEnumDef`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrEnumVariant {
    pub name: String,
    pub fields: Vec<IrType>,
}

/// Nominal algebraic enum definition registered in [`IrModule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrEnumDef {
    pub id: EnumId,
    pub name: String,
    pub variants: Vec<IrEnumVariant>,
}

impl IrType {
    pub fn from_int_type(it: IntType) -> Self {
        match it {
            IntType::I8 => Self::I8,
            IntType::I16 => Self::I16,
            IntType::I32 => Self::I32,
            IntType::I64 => Self::I64,
            IntType::U8 => Self::U8,
            IntType::U16 => Self::U16,
            IntType::U32 => Self::U32,
            IntType::U64 => Self::U64,
        }
    }

    pub fn int_type(&self) -> Option<IntType> {
        match self {
            Self::I8 => Some(IntType::I8),
            Self::I16 => Some(IntType::I16),
            Self::I32 => Some(IntType::I32),
            Self::I64 => Some(IntType::I64),
            Self::U8 => Some(IntType::U8),
            Self::U16 => Some(IntType::U16),
            Self::U32 => Some(IntType::U32),
            Self::U64 => Some(IntType::U64),
            _ => None,
        }
    }

    pub fn is_int(&self) -> bool {
        self.int_type().is_some()
    }

    pub fn is_signed_int(&self) -> bool {
        self.int_type().is_some_and(IntType::is_signed)
    }

    pub fn int_bits(&self) -> Option<u32> {
        self.int_type().map(IntType::bits)
    }

    pub fn int_byte_size(&self) -> Option<u32> {
        self.int_type().map(IntType::byte_size)
    }

    pub fn from_velo_type(
        ty: &Type,
        struct_ids: &HashMap<String, StructId>,
        enum_ids: &HashMap<String, EnumId>,
    ) -> Self {
        match ty {
            Type::Unit | Type::Never | Type::Poison => Self::Unit,
            Type::Bool => Self::Bool,
            Type::Int(it) => Self::from_int_type(*it),
            Type::Decimal | Type::BigDecimal | Type::Percentage => Self::Decimal,
            Type::DecimalFixed { precision, scale } => Self::DecimalFixed {
                precision: *precision,
                scale: *scale,
            },
            Type::Float32 | Type::Float64 => Self::F64,
            Type::String => Self::String,
            Type::Money(c) => Self::Money(c.0.clone()),
            Type::DynamicMoney => Self::DynamicMoney,
            Type::Rate { from, to } => Self::Rate {
                from: from.0.clone(),
                to: to.0.clone(),
            },
            Type::RoundingMode => Self::RoundingMode,
            Type::DecimalError => Self::DecimalError,
            Type::Error => Self::Error,
            Type::Result(ok, err) => Self::Result(
                Box::new(Self::from_velo_type(ok, struct_ids, enum_ids)),
                Box::new(Self::from_velo_type(err, struct_ids, enum_ids)),
            ),
            Type::Option(inner) => {
                Self::Option(Box::new(Self::from_velo_type(inner, struct_ids, enum_ids)))
            }
            Type::Vec(elem) => {
                Self::Vec(Box::new(Self::from_velo_type(elem, struct_ids, enum_ids)))
            }
            Type::Box(inner) => {
                Self::Box(Box::new(Self::from_velo_type(inner, struct_ids, enum_ids)))
            }
            Type::HashMap(k, v) => Self::HashMap(
                Box::new(Self::from_velo_type(k, struct_ids, enum_ids)),
                Box::new(Self::from_velo_type(v, struct_ids, enum_ids)),
            ),
            Type::HashSet(elem) => Self::HashMap(
                Box::new(Self::from_velo_type(elem, struct_ids, enum_ids)),
                Box::new(Self::Unit),
            ),
            Type::CancelToken => Self::CancelToken,
            Type::TaskGroup(t) => struct_ids
                .get(&format!("__TaskGroup__{t}"))
                .copied()
                .map(Self::Struct)
                .unwrap_or(Self::Unit),
            Type::TaskReport(t) => struct_ids
                .get(&format!("__TaskReport__{t}"))
                .copied()
                .map(Self::Struct)
                .unwrap_or(Self::Unit),
            Type::Slice(elem) => {
                Self::Slice(Box::new(Self::from_velo_type(elem, struct_ids, enum_ids)))
            }
            Type::MutSlice(elem) => {
                Self::MutSlice(Box::new(Self::from_velo_type(elem, struct_ids, enum_ids)))
            }
            Type::RawPtr { mutable, inner } => Self::RawPtr {
                mutable: *mutable,
                inner: Box::new(Self::from_velo_type(inner, struct_ids, enum_ids)),
            },
            Type::Arena => Self::Arena,
            Type::Fn {
                params,
                return_type,
            } => Self::Fn {
                params: params
                    .iter()
                    .map(|p| Self::from_velo_type(p, struct_ids, enum_ids))
                    .collect(),
                return_type: Box::new(Self::from_velo_type(return_type, struct_ids, enum_ids)),
            },
            Type::Ref { mutable, inner } => Self::Ref {
                mutable: *mutable,
                inner: Box::new(Self::from_velo_type(inner, struct_ids, enum_ids)),
            },
            Type::Tuple(elems) => {
                if elems.is_empty() {
                    Self::Unit
                } else {
                    Self::Tuple(
                        elems
                            .iter()
                            .map(|e| Self::from_velo_type(e, struct_ids, enum_ids))
                            .collect(),
                    )
                }
            }
            Type::Struct(name) => struct_ids
                .get(name)
                .copied()
                .map(Self::Struct)
                .unwrap_or(Self::Unit),
            Type::Enum(name) => enum_ids
                .get(name)
                .copied()
                .map(Self::Enum)
                .unwrap_or(Self::Unit),
            Type::Named(name) => struct_ids
                .get(name)
                .copied()
                .map(Self::Struct)
                .or_else(|| enum_ids.get(name).copied().map(Self::Enum))
                .unwrap_or(Self::Unit),
        }
    }

    pub fn is_decimal_like(&self) -> bool {
        matches!(self, Self::Decimal | Self::DecimalFixed { .. })
    }

    /// Canonical key kind tag shared across IR, WASM, and LLVM Native (`VELO-SPEC-017`):
    /// `0 = String`, `1 = Int64`, `2 = Bool`, `3 = Decimal`.
    pub fn hash_key_kind(&self) -> Option<u32> {
        match self {
            Self::String => Some(0),
            Self::I8
            | Self::I16
            | Self::I32
            | Self::I64
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::U64 => Some(1),
            Self::Bool => Some(2),
            Self::Decimal | Self::DecimalFixed { .. } => Some(3),
            Self::Ref { inner, .. } => inner.hash_key_kind(),
            _ => None,
        }
    }

    pub fn is_aggregate(&self) -> bool {
        matches!(
            self,
            Self::Struct(_)
                | Self::Enum(_)
                | Self::Tuple(_)
                | Self::Option(_)
                | Self::DynamicMoney
        )
    }

    /// Returns `true` for primitive Copy types. For full structural Copy checks
    /// including user `Struct`/`Enum` definitions, use [`IrModule::is_type_copy`].
    pub fn is_copy(&self) -> bool {
        match self {
            Self::Unit
            | Self::Bool
            | Self::I8
            | Self::I16
            | Self::I32
            | Self::I64
            | Self::U8
            | Self::U16
            | Self::U32
            | Self::U64
            | Self::Decimal
            | Self::DecimalFixed { .. }
            | Self::F64
            | Self::Money(_)
            | Self::Rate { .. }
            | Self::RoundingMode
            | Self::DecimalError
            | Self::Error
            | Self::CancelToken
            | Self::Slice(_)
            | Self::RawPtr { .. }
            | Self::Fn { .. }
            | Self::OpaquePtr => true,
            Self::Ref { mutable, .. } => !mutable,
            Self::String
            | Self::DynamicMoney
            | Self::Vec(_)
            | Self::Box(_)
            | Self::MutSlice(_)
            | Self::HashMap(_, _)
            | Self::Arena
            | Self::Struct(_)
            | Self::Enum(_) => false,
            Self::Option(inner) => inner.is_copy(),
            Self::Tuple(elems) => elems.iter().all(Self::is_copy),
            Self::Result(ok, err) => ok.is_copy() && err.is_copy(),
        }
    }
}

impl fmt::Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("unit"),
            Self::Bool => f.write_str("bool"),
            Self::I8 => f.write_str("i8"),
            Self::I16 => f.write_str("i16"),
            Self::I32 => f.write_str("i32"),
            Self::I64 => f.write_str("i64"),
            Self::U8 => f.write_str("u8"),
            Self::U16 => f.write_str("u16"),
            Self::U32 => f.write_str("u32"),
            Self::U64 => f.write_str("u64"),
            Self::Decimal => f.write_str("dec128"),
            Self::DecimalFixed { precision, scale } => write!(f, "dec<{precision},{scale}>"),
            Self::F64 => f.write_str("f64"),
            Self::String => f.write_str("str"),
            Self::Money(c) => write!(f, "money<{c}>"),
            Self::DynamicMoney => f.write_str("dyn_money"),
            Self::Rate { from, to } => write!(f, "rate<{from},{to}>"),
            Self::RoundingMode => f.write_str("rounding_mode"),
            Self::DecimalError => f.write_str("dec_err"),
            Self::Error => f.write_str("err"),
            Self::Result(ok, err) => write!(f, "result<{ok}, {err}>"),
            Self::Option(inner) => write!(f, "option<{inner}>"),
            Self::Vec(elem) => write!(f, "vec<{elem}>"),
            Self::Box(inner) => write!(f, "box<{inner}>"),
            Self::HashMap(k, v) => write!(f, "hashmap<{k}, {v}>"),
            Self::CancelToken => f.write_str("cancel_token"),
            Self::Slice(elem) => write!(f, "slice<{elem}>"),
            Self::MutSlice(elem) => write!(f, "mut_slice<{elem}>"),
            Self::RawPtr {
                mutable: false,
                inner,
            } => write!(f, "*const {inner}"),
            Self::RawPtr {
                mutable: true,
                inner,
            } => write!(f, "*mut {inner}"),
            Self::Arena => f.write_str("arena"),
            Self::Fn {
                params,
                return_type,
            } => {
                f.write_str("fn(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{p}")?;
                }
                write!(f, ")->{return_type}")
            }
            Self::OpaquePtr => f.write_str("opaque_ptr"),
            Self::Struct(sid) => write!(f, "struct#{}", sid.0),
            Self::Enum(eid) => write!(f, "enum#{}", eid.0),
            Self::Tuple(elems) => {
                f.write_str("(")?;
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{e}")?;
                }
                f.write_str(")")
            }
            Self::Ref { mutable: true, inner } => write!(f, "&mut {inner}"),
            Self::Ref { mutable: false, inner } => write!(f, "&{inner}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone)]
pub struct IrModule {
    pub ir_version: (u16, u16, u16),
    pub name: String,
    pub strings: Vec<String>,
    pub structs: Vec<IrStructDef>,
    pub enums: Vec<IrEnumDef>,
    pub extern_functions: Vec<IrExternFunction>,
    pub functions: Vec<IrFunction>,
    pub entry: Option<FuncId>,
}

/// Foreign ABI function declaration imported via `extern "C" { ... }` (VELO-SPEC-014).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrExternFunction {
    pub id: ExternFuncId,
    pub is_pub: bool,
    pub name: String,
    pub link_name: String,
    pub abi: String,
    pub params: Vec<(String, IrType)>,
    pub return_type: IrType,
    pub span: Span,
}

impl IrModule {
    pub fn intern_string(&mut self, s: String) -> StringId {
        if let Some(pos) = self.strings.iter().position(|x| x == &s) {
            return StringId(pos as u32);
        }
        let id = StringId(self.strings.len() as u32);
        self.strings.push(s);
        id
    }

    /// Whether two copies of a `ty` value would share memory that can change: a `Vec`, `HashMap`,
    /// `HashSet` or `Box` is a handle (VELO-SPEC-047).
    pub fn holds_collection(&self, ty: &IrType) -> bool {
        fn go(m: &IrModule, ty: &IrType, seen: &mut Vec<IrType>) -> bool {
            match ty {
                IrType::Vec(_) | IrType::HashMap(..) | IrType::Box(_) => true,
                IrType::Option(t) => go(m, t, seen),
                IrType::Result(a, b) => go(m, a, seen) || go(m, b, seen),
                IrType::Tuple(ts) => ts.iter().any(|t| go(m, t, seen)),
                IrType::Struct(_) | IrType::Enum(_) if seen.contains(ty) => false,
                IrType::Struct(id) => {
                    seen.push(ty.clone());
                    m.structs[id.0 as usize].fields.iter().any(|(_, t)| go(m, t, seen))
                }
                IrType::Enum(id) => {
                    seen.push(ty.clone());
                    let variants = &m.enums[id.0 as usize].variants;
                    variants.iter().flat_map(|v| &v.fields).any(|t| go(m, t, seen))
                }
                _ => false,
            }
        }
        go(self, ty, &mut Vec::new())
    }

    /// Structural Copy predicate over `IrModule` structs, enums, options, and tuples (VELO-SPEC-010/011).
    pub fn is_type_copy(&self, ty: &IrType) -> bool {
        match ty {
            IrType::Unit
            | IrType::Bool
            | IrType::I8
            | IrType::I16
            | IrType::I32
            | IrType::I64
            | IrType::U8
            | IrType::U16
            | IrType::U32
            | IrType::U64
            | IrType::Decimal
            | IrType::DecimalFixed { .. }
            | IrType::F64
            | IrType::Money(_)
            | IrType::Rate { .. }
            | IrType::RoundingMode
            | IrType::DecimalError
            | IrType::Error
            | IrType::CancelToken
            | IrType::Slice(_)
            | IrType::RawPtr { .. }
            | IrType::Fn { .. }
            | IrType::OpaquePtr => true,
            IrType::Ref { mutable, .. } => !mutable,
            IrType::String
            | IrType::DynamicMoney
            | IrType::Vec(_)
            | IrType::Box(_)
            | IrType::MutSlice(_)
            | IrType::HashMap(_, _)
            | IrType::Arena => false,
            IrType::Option(inner) => self.is_type_copy(inner),
            IrType::Tuple(elems) => elems.iter().all(|e| self.is_type_copy(e)),
            IrType::Struct(sid) => self
                .structs
                .get(sid.0 as usize)
                .is_some_and(|s| s.fields.iter().all(|(_, fty)| self.is_type_copy(fty))),
            IrType::Enum(eid) => self.enums.get(eid.0 as usize).is_some_and(|e| {
                e.variants
                    .iter()
                    .all(|v| v.fields.iter().all(|fty| self.is_type_copy(fty)))
            }),
            IrType::Result(ok, err) => self.is_type_copy(ok) && self.is_type_copy(err),
        }
    }

    /// Looks up the element type at `field_index` on a `Struct` or `Tuple` (auto-dereferencing `Ref`).
    pub fn field_type_at(&self, base_ty: &IrType, field_index: u32) -> Option<IrType> {
        let deref = match base_ty {
            IrType::Ref { inner, .. } => inner.as_ref(),
            other => other,
        };
        match deref {
            IrType::Struct(sid) => self
                .structs
                .get(sid.0 as usize)
                .and_then(|s| s.fields.get(field_index as usize))
                .map(|(_, ty)| ty.clone()),
            IrType::Tuple(elems) => elems.get(field_index as usize).cloned(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IrLocal {
    pub id: LocalId,
    pub name: String,
    pub ty: IrType,
    pub mutable: bool,
    pub is_param: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub id: FuncId,
    pub is_pub: bool,
    pub extern_abi: Option<String>,
    pub link_name: Option<String>,
    pub name: String,
    pub params: Vec<(String, IrType)>,
    pub return_type: IrType,
    pub effects: Vec<String>,
    pub locals: Vec<IrLocal>,
    pub blocks: Vec<BasicBlock>,
}

impl IrFunction {
    /// Returns the unmangled export / link symbol name for C-ABI or WASM exports.
    pub fn export_name(&self) -> &str {
        self.link_name.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub id: BlockId,
    pub instructions: Vec<Instruction>,
    pub terminator: Option<Terminator>,
}

#[derive(Debug, Clone)]
pub struct Instruction {
    pub result: ValueId,
    pub ty: IrType,
    pub kind: InstKind,
    pub span: Span,
}

/// Internal functions of the standard library behind `InstKind::Sys`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SysOp {
    /// The bytes of a `String`, without copying them.
    StrBytes,
    /// `String::from_utf8` of bytes that nothing else uses, without copying them.
    StrAdopt,
    BytesAppend,
    /// A new `Vec<UInt8>` of that many zeros.
    BytesZero,
    BytesClear,
    /// Position of a byte from another position on, or -1.
    BytesFind,
    FsOpenRead,
    FsOpenWrite,
    FsRead,
    FsWrite,
    FsClose,
    IoWrite,
}

impl SysOp {
    pub const ALL: [(SysOp, &'static str); 12] = [
        (SysOp::StrBytes, "__velo_str_bytes"),
        (SysOp::StrAdopt, "__velo_str_adopt"),
        (SysOp::BytesAppend, "__velo_bytes_append"),
        (SysOp::BytesZero, "__velo_bytes_zero"),
        (SysOp::BytesClear, "__velo_bytes_clear"),
        (SysOp::BytesFind, "__velo_bytes_find"),
        (SysOp::FsOpenRead, "__velo_fs_open_read"),
        (SysOp::FsOpenWrite, "__velo_fs_open_write"),
        (SysOp::FsRead, "__velo_fs_read"),
        (SysOp::FsWrite, "__velo_fs_write"),
        (SysOp::FsClose, "__velo_fs_close"),
        (SysOp::IoWrite, "__velo_io_write"),
    ];

    pub fn from_name(name: &str) -> Option<SysOp> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(op, _)| *op)
    }

    /// Only works with memory, so it can run on any thread and needs no permission.
    pub fn is_pure(self) -> bool {
        !matches!(
            self,
            SysOp::FsOpenRead
                | SysOp::FsOpenWrite
                | SysOp::FsRead
                | SysOp::FsWrite
                | SysOp::FsClose
                | SysOp::IoWrite
        )
    }
}

#[derive(Debug, Clone)]
pub enum InstKind {
    ConstUnit,
    ConstBool(bool),
    ConstInt(i64),
    ConstDecimal(Decimal),
    ConstFloat64(u64),
    ConstString(StringId),
    ConstRoundingMode(RoundingMode),
    ConstError(i32),

    ParamGet(u32),
    LocalGet(LocalId),
    LocalSet(LocalId, ValueId),
    Borrow {
        local: LocalId,
        mutable: bool,
    },
    BorrowField {
        local: LocalId,
        path: Vec<u32>,
        mutable: bool,
    },
    Deref(ValueId),

    StructNew {
        struct_id: StructId,
        fields: Vec<ValueId>,
    },
    TupleNew(Vec<ValueId>),
    FieldGet {
        base: ValueId,
        field_index: u32,
    },
    FieldSet {
        local: LocalId,
        path: Vec<u32>,
        value: ValueId,
    },

    IntAdd(ValueId, ValueId),
    IntSub(ValueId, ValueId),
    IntMul(ValueId, ValueId),
    IntDiv(ValueId, ValueId),
    IntRem(ValueId, ValueId),
    IntNeg(ValueId),
    IntCmp(CmpOp, ValueId, ValueId),
    IntBitAnd(ValueId, ValueId),
    IntBitOr(ValueId, ValueId),
    IntBitXor(ValueId, ValueId),
    IntBitNot(ValueId),
    IntShl(ValueId, ValueId),
    IntShr(ValueId, ValueId),
    IntWrapAdd(ValueId, ValueId),
    IntWrapSub(ValueId, ValueId),
    IntWrapMul(ValueId, ValueId),
    IntRotL(ValueId, ValueId),
    IntRotR(ValueId, ValueId),
    IntCast {
        src: ValueId,
        src_ty: IrType,
        dst_ty: IrType,
    },
    IntTryCast {
        src: ValueId,
        src_ty: IrType,
        dst_ty: IrType,
    },

    DecAdd(ValueId, ValueId),
    DecSub(ValueId, ValueId),
    DecMul(ValueId, ValueId),
    DecDivExact(ValueId, ValueId),
    DecDivRound {
        lhs: ValueId,
        rhs: ValueId,
        scale: ValueId,
        mode: ValueId,
    },
    DecRound {
        val: ValueId,
        scale: ValueId,
        mode: ValueId,
    },
    DecNeg(ValueId),
    DecCmp(CmpOp, ValueId, ValueId),
    DecFromI64(ValueId),

    FloatAdd(ValueId, ValueId),
    FloatSub(ValueId, ValueId),
    FloatMul(ValueId, ValueId),
    FloatDiv(ValueId, ValueId),
    FloatNeg(ValueId),
    FloatCmp(CmpOp, ValueId, ValueId),

    BoolNot(ValueId),
    BoolEq(ValueId, ValueId),
    BoolNe(ValueId, ValueId),
    StrEq(ValueId, ValueId),
    StrConcat(ValueId, ValueId),
    StrLen(ValueId),
    StrContains(ValueId, ValueId),
    StrTrim(ValueId),
    /// `.to_string()` of an integer, `Bool` or `Decimal`: the text `print` writes.
    ToStr(ValueId),
    StrStartsWith(ValueId, ValueId),
    StrEndsWith(ValueId, ValueId),
    StrToUpper(ValueId),
    StrToLower(ValueId),
    StrSplit {
        str_val: ValueId,
        sep: ValueId,
    },
    StrAsBytes(ValueId),
    StrFromUtf8(ValueId),
    StrByteAt {
        str_val: ValueId,
        index: ValueId,
    },
    DecParse(ValueId),
    Int64Parse(ValueId),

    VecNew(Vec<ValueId>),
    VecLen(ValueId),
    VecPush {
        vec: ValueId,
        value: ValueId,
    },
    VecPop(ValueId),
    VecGet {
        vec: ValueId,
        index: ValueId,
    },
    VecSet {
        vec: ValueId,
        index: ValueId,
        value: ValueId,
    },
    /// Reference to an element in place, without copying it (VELO-SPEC-047).
    VecElemRef {
        vec: ValueId,
        index: ValueId,
    },
    SliceElemRef {
        slice: ValueId,
        index: ValueId,
    },
    /// New `Vec` with the same element bytes; collections inside elements stay shared.
    VecCopy(ValueId),
    VecSwap {
        vec: ValueId,
        i: ValueId,
        j: ValueId,
    },

    // Owned-Heap Indirection (`Box<T>`, `VELO-SPEC-021`)
    BoxNew(ValueId),
    BoxGet(ValueId),
    BoxAsRef(ValueId),
    BoxSet {
        boxed: ValueId,
        value: ValueId,
    },

    MapNew,
    MapLen(ValueId),
    MapInsert {
        map: ValueId,
        key: ValueId,
        value: ValueId,
    },
    MapGet {
        map: ValueId,
        key: ValueId,
    },
    MapContainsKey {
        map: ValueId,
        key: ValueId,
    },
    MapRemove {
        map: ValueId,
        key: ValueId,
    },
    MapKeys(ValueId),
    MapValues(ValueId),

    // Structured Concurrency (`VELO-SPEC-018`) & Error codes
    CancelTokenNew,
    CancelTokenCancel(ValueId),
    CancelTokenIsCancelled(ValueId),
    TaskEffectBarrier,
    ErrorFromCode(ValueId),
    ErrorCode(ValueId),

    SliceFromVec {
        vec: ValueId,
        start: ValueId,
        end: ValueId,
    },
    SliceSub {
        slice: ValueId,
        start: ValueId,
        end: ValueId,
    },
    SliceLen(ValueId),
    SliceGet {
        slice: ValueId,
        index: ValueId,
    },
    SliceSet {
        slice: ValueId,
        index: ValueId,
        value: ValueId,
    },
    SliceSwap {
        slice: ValueId,
        i: ValueId,
        j: ValueId,
    },
    SliceAsImmut(ValueId),

    ClosureEnvNew {
        struct_id: StructId,
        fields: Vec<ValueId>,
    },
    ClosureEnvGet {
        env: ValueId,
        struct_id: StructId,
        field_index: u32,
    },
    MakeClosure {
        func: FuncId,
        env: Option<ValueId>,
    },
    CallIndirect {
        callee: ValueId,
        args: Vec<ValueId>,
    },

    // Independent calls that native code may make ahead of time on other threads, while the
    // program still collects their results in order (`VELO-SPEC-049`). WASM ignores them.
    /// Announces `len` calls: one function with each element of a collection, or each function
    /// of a `Vec` with the same argument. The result identifies the batch.
    BatchStart {
        calls: ValueId,
        arg: ValueId,
        len: ValueId,
    },
    /// The next `CallIndirect` of the block is call `index` of the batch.
    BatchNext {
        batch: ValueId,
        index: ValueId,
    },
    /// No more results will be asked for.
    BatchEnd(ValueId),

    MakeDynamicMoney {
        currency: ValueId,
        amount: ValueId,
    },
    DynamicMoneyCurrency(ValueId),
    DynamicMoneyAmount(ValueId),

    MakeOk(ValueId),
    MakeErr(ValueId),
    ResultIsOk(ValueId),
    ResultIsErr(ValueId),
    ResultUnwrap(ValueId),
    ResultUnwrapErr(ValueId),

    MakeSome(ValueId),
    MakeNone,
    OptionIsSome(ValueId),
    OptionUnwrap(ValueId),

    EnumNew {
        enum_id: EnumId,
        variant: u32,
        fields: Vec<ValueId>,
    },
    EnumTag(ValueId),
    EnumField {
        base: ValueId,
        variant: u32,
        field_index: u32,
    },

    MakeMoney {
        currency: String,
        amount: ValueId,
    },
    MoneyAmount(ValueId),
    MakeRate {
        from: String,
        to: String,
        factor: ValueId,
    },
    MoneyConvert {
        money: ValueId,
        rate: ValueId,
        scale: ValueId,
        mode: ValueId,
    },

    Call {
        callee: FuncId,
        args: Vec<ValueId>,
    },
    ExternCall {
        callee: ExternFuncId,
        args: Vec<ValueId>,
    },
    PrintStr(ValueId),
    PrintInt(ValueId),
    PrintDec(ValueId),
    PrintBool(ValueId),
    FsReadBytes(ValueId),
    FsWriteBytes {
        path: ValueId,
        data: ValueId,
    },
    FsExists(ValueId),
    /// Operations that work with files and text in parts (`VELO-SPEC-050`).
    Sys {
        op: SysOp,
        args: Vec<ValueId>,
    },
    IoEprintStr(ValueId),
    IoReadLineBytes,
    EnvArgs,
    EnvVar(ValueId),
    ProcessExit(ValueId),
    CryptoRandomBytes(ValueId),
    /// Milliseconds since 1970-01-01T00:00Z from the system clock: `Result<Int64, Error>`.
    ClockNowMs,
    UnsafeEffectBarrier,
    PtrNull,
    PtrOf(ValueId),
    PtrIsNull(ValueId),
    PtrCastConst(ValueId),
    PtrOffset {
        ptr: ValueId,
        delta: ValueId,
    },
    PtrRead(ValueId),
    PtrWrite {
        ptr: ValueId,
        value: ValueId,
    },
    ArenaNew(ValueId),
    ArenaCap(ValueId),
    ArenaUsed(ValueId),
    ArenaReset {
        arena: ValueId,
        zeroize: bool,
    },
    ArenaAllocBytes {
        arena: ValueId,
        size: ValueId,
        align: ValueId,
    },
    ArenaAllocRaw {
        arena: ValueId,
        size: ValueId,
        align: ValueId,
    },
    CryptoZeroize(ValueId),
    CryptoCtEq {
        a: ValueId,
        b: ValueId,
    },
    CryptoCtSelect {
        choice: ValueId,
        a: ValueId,
        b: ValueId,
    },
    Assert {
        cond: ValueId,
        msg: Option<StringId>,
    },
}

impl InstKind {
    /// Calls `f` once per SSA operand, in evaluation order. The match is exhaustive on purpose:
    /// a new instruction does not compile until its operands are listed here.
    pub fn for_each_operand(&self, mut f: impl FnMut(ValueId)) {
        match self {
            Self::ConstUnit
            | Self::ConstBool(..)
            | Self::ConstInt(..)
            | Self::ConstDecimal(..)
            | Self::ConstFloat64(..)
            | Self::ConstString(..)
            | Self::ConstRoundingMode(..)
            | Self::ConstError(..)
            | Self::ParamGet(..)
            | Self::LocalGet(..)
            | Self::Borrow { .. }
            | Self::BorrowField { .. }
            | Self::MapNew
            | Self::CancelTokenNew
            | Self::TaskEffectBarrier
            | Self::MakeNone
            | Self::IoReadLineBytes
            | Self::EnvArgs
            | Self::ClockNowMs
            | Self::UnsafeEffectBarrier
            | Self::PtrNull => {}
            Self::LocalSet(_, a)
            | Self::Deref(a)
            | Self::IntNeg(a)
            | Self::IntBitNot(a)
            | Self::DecNeg(a)
            | Self::DecFromI64(a)
            | Self::FloatNeg(a)
            | Self::BoolNot(a)
            | Self::StrLen(a)
            | Self::StrTrim(a)
            | Self::ToStr(a)
            | Self::StrToUpper(a)
            | Self::StrToLower(a)
            | Self::StrAsBytes(a)
            | Self::StrFromUtf8(a)
            | Self::DecParse(a)
            | Self::Int64Parse(a)
            | Self::VecLen(a)
            | Self::VecCopy(a)
            | Self::VecPop(a)
            | Self::BoxNew(a)
            | Self::BoxGet(a)
            | Self::BoxAsRef(a)
            | Self::MapLen(a)
            | Self::MapKeys(a)
            | Self::MapValues(a)
            | Self::CancelTokenCancel(a)
            | Self::CancelTokenIsCancelled(a)
            | Self::ErrorFromCode(a)
            | Self::ErrorCode(a)
            | Self::SliceLen(a)
            | Self::SliceAsImmut(a)
            | Self::DynamicMoneyCurrency(a)
            | Self::DynamicMoneyAmount(a)
            | Self::MakeOk(a)
            | Self::MakeErr(a)
            | Self::ResultIsOk(a)
            | Self::ResultIsErr(a)
            | Self::ResultUnwrap(a)
            | Self::ResultUnwrapErr(a)
            | Self::MakeSome(a)
            | Self::OptionIsSome(a)
            | Self::OptionUnwrap(a)
            | Self::EnumTag(a)
            | Self::MoneyAmount(a)
            | Self::PrintStr(a)
            | Self::PrintInt(a)
            | Self::PrintDec(a)
            | Self::PrintBool(a)
            | Self::FsReadBytes(a)
            | Self::FsExists(a)
            | Self::IoEprintStr(a)
            | Self::EnvVar(a)
            | Self::ProcessExit(a)
            | Self::CryptoRandomBytes(a)
            | Self::PtrOf(a)
            | Self::PtrIsNull(a)
            | Self::PtrCastConst(a)
            | Self::PtrRead(a)
            | Self::ArenaNew(a)
            | Self::ArenaCap(a)
            | Self::ArenaUsed(a)
            | Self::CryptoZeroize(a) => f(*a),
            Self::IntAdd(a, b)
            | Self::IntSub(a, b)
            | Self::IntMul(a, b)
            | Self::IntDiv(a, b)
            | Self::IntRem(a, b)
            | Self::IntCmp(_, a, b)
            | Self::IntBitAnd(a, b)
            | Self::IntBitOr(a, b)
            | Self::IntBitXor(a, b)
            | Self::IntShl(a, b)
            | Self::IntShr(a, b)
            | Self::IntWrapAdd(a, b)
            | Self::IntWrapSub(a, b)
            | Self::IntWrapMul(a, b)
            | Self::IntRotL(a, b)
            | Self::IntRotR(a, b)
            | Self::DecAdd(a, b)
            | Self::DecSub(a, b)
            | Self::DecMul(a, b)
            | Self::DecDivExact(a, b)
            | Self::DecCmp(_, a, b)
            | Self::FloatAdd(a, b)
            | Self::FloatSub(a, b)
            | Self::FloatMul(a, b)
            | Self::FloatDiv(a, b)
            | Self::FloatCmp(_, a, b)
            | Self::BoolEq(a, b)
            | Self::BoolNe(a, b)
            | Self::StrEq(a, b)
            | Self::StrConcat(a, b)
            | Self::StrContains(a, b)
            | Self::StrStartsWith(a, b)
            | Self::StrEndsWith(a, b) => { f(*a); f(*b); }
            Self::StructNew { fields, .. } => { fields.iter().for_each(|v| f(*v)); }
            Self::TupleNew(vs) => vs.iter().for_each(|v| f(*v)),
            Self::FieldGet { base, .. } => { f(*base); }
            Self::FieldSet { value, .. } => { f(*value); }
            Self::IntCast { src, .. } => { f(*src); }
            Self::IntTryCast { src, .. } => { f(*src); }
            Self::DecDivRound { lhs, rhs, scale, mode } => { f(*lhs); f(*rhs); f(*scale); f(*mode); }
            Self::DecRound { val, scale, mode } => { f(*val); f(*scale); f(*mode); }
            Self::StrSplit { str_val, sep } => { f(*str_val); f(*sep); }
            Self::StrByteAt { str_val, index } => { f(*str_val); f(*index); }
            Self::VecNew(vs) => vs.iter().for_each(|v| f(*v)),
            Self::VecPush { vec, value } => { f(*vec); f(*value); }
            Self::VecGet { vec, index } | Self::VecElemRef { vec, index } => { f(*vec); f(*index); }
            Self::VecSet { vec, index, value } => { f(*vec); f(*index); f(*value); }
            Self::VecSwap { vec, i, j } => { f(*vec); f(*i); f(*j); }
            Self::BoxSet { boxed, value } => { f(*boxed); f(*value); }
            Self::MapInsert { map, key, value } => { f(*map); f(*key); f(*value); }
            Self::MapGet { map, key } => { f(*map); f(*key); }
            Self::MapContainsKey { map, key } => { f(*map); f(*key); }
            Self::MapRemove { map, key } => { f(*map); f(*key); }
            Self::SliceFromVec { vec, start, end } => { f(*vec); f(*start); f(*end); }
            Self::SliceSub { slice, start, end } => { f(*slice); f(*start); f(*end); }
            Self::SliceGet { slice, index } | Self::SliceElemRef { slice, index } => { f(*slice); f(*index); }
            Self::SliceSet { slice, index, value } => { f(*slice); f(*index); f(*value); }
            Self::SliceSwap { slice, i, j } => { f(*slice); f(*i); f(*j); }
            Self::ClosureEnvNew { fields, .. } => { fields.iter().for_each(|v| f(*v)); }
            Self::ClosureEnvGet { env, .. } => { f(*env); }
            Self::MakeClosure { env, .. } => { env.iter().for_each(|v| f(*v)); }
            Self::CallIndirect { callee, args } => { f(*callee); args.iter().for_each(|v| f(*v)); }
            Self::BatchStart { calls, arg, len } => { f(*calls); f(*arg); f(*len); }
            Self::BatchNext { batch, index } => { f(*batch); f(*index); }
            Self::BatchEnd(batch) => { f(*batch); }
            Self::Sys { args, .. } => { args.iter().for_each(|v| f(*v)); }
            Self::MakeDynamicMoney { currency, amount } => { f(*currency); f(*amount); }
            Self::EnumNew { fields, .. } => { fields.iter().for_each(|v| f(*v)); }
            Self::EnumField { base, .. } => { f(*base); }
            Self::MakeMoney { amount, .. } => { f(*amount); }
            Self::MakeRate { factor, .. } => { f(*factor); }
            Self::MoneyConvert { money, rate, scale, mode } => { f(*money); f(*rate); f(*scale); f(*mode); }
            Self::Call { args, .. } => { args.iter().for_each(|v| f(*v)); }
            Self::ExternCall { args, .. } => { args.iter().for_each(|v| f(*v)); }
            Self::FsWriteBytes { path, data } => { f(*path); f(*data); }
            Self::PtrOffset { ptr, delta } => { f(*ptr); f(*delta); }
            Self::PtrWrite { ptr, value } => { f(*ptr); f(*value); }
            Self::ArenaReset { arena, .. } => { f(*arena); }
            Self::ArenaAllocBytes { arena, size, align } => { f(*arena); f(*size); f(*align); }
            Self::ArenaAllocRaw { arena, size, align } => { f(*arena); f(*size); f(*align); }
            Self::CryptoCtEq { a, b } => { f(*a); f(*b); }
            Self::CryptoCtSelect { choice, a, b } => { f(*choice); f(*a); f(*b); }
            Self::Assert { cond, .. } => { f(*cond); }
        }
    }
}


#[derive(Debug, Clone)]
pub enum Terminator {
    Return(ValueId),
    Jump(BlockId),
    Branch {
        cond: ValueId,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Trap(AbiStatus),
}

/// Deterministic AST -> VELO IR lowering preserving strict left-to-right evaluation.
pub fn lower_program(
    module_name: impl Into<String>,
    program: &ast::Program,
    resolution: &Resolution,
    checked: &CheckedProgram,
) -> IrModule {
    let mut struct_ids: HashMap<String, StructId> = HashMap::new();
    for (idx, name) in checked.struct_order.iter().enumerate() {
        struct_ids.insert(name.clone(), StructId(idx as u32));
    }

    let mut enum_ids: HashMap<String, EnumId> = HashMap::new();
    for (idx, name) in checked.enum_order.iter().enumerate() {
        enum_ids.insert(name.clone(), EnumId(idx as u32));
    }

    let mut structs = Vec::with_capacity(checked.struct_order.len());
    for name in &checked.struct_order {
        let sid = struct_ids[name];
        let info = &checked.structs[name];
        let fields = info
            .fields
            .iter()
            .map(|(fname, fty)| {
                (
                    fname.clone(),
                    IrType::from_velo_type(fty, &struct_ids, &enum_ids),
                )
            })
            .collect();
        structs.push(IrStructDef {
            id: sid,
            name: name.clone(),
            fields,
            is_repr_c: info.is_repr_c,
        });
    }

    let mut enums = Vec::with_capacity(checked.enum_order.len());
    for name in &checked.enum_order {
        let eid = enum_ids[name];
        let info = &checked.enums[name];
        let variants = info
            .variants
            .iter()
            .map(|v| IrEnumVariant {
                name: v.name.clone(),
                fields: v
                    .fields
                    .iter()
                    .map(|fty| IrType::from_velo_type(fty, &struct_ids, &enum_ids))
                    .collect(),
            })
            .collect();
        enums.push(IrEnumDef {
            id: eid,
            name: name.clone(),
            variants,
        });
    }

    // Pre-intern deterministic synthetic structs for every `TaskGroup<T>` / `TaskReport<T>` used
    let mut task_payloads: Vec<(String, Type)> = Vec::new();
    let mut seen_task_payloads: std::collections::HashSet<String> = std::collections::HashSet::new();
    fn collect_task_payloads(
        ty: &Type,
        seen: &mut std::collections::HashSet<String>,
        out: &mut Vec<(String, Type)>,
    ) {
        match ty {
            Type::TaskGroup(inner) | Type::TaskReport(inner) => {
                collect_task_payloads(inner, seen, out);
                let key = format!("{inner}");
                if seen.insert(key.clone()) {
                    out.push((key, inner.as_ref().clone()));
                }
            }
            Type::Ref { inner, .. }
            | Type::Vec(inner)
            | Type::Box(inner)
            | Type::Slice(inner)
            | Type::MutSlice(inner)
            | Type::HashSet(inner)
            | Type::Option(inner) => collect_task_payloads(inner, seen, out),
            Type::HashMap(k, v) | Type::Result(k, v) => {
                collect_task_payloads(k, seen, out);
                collect_task_payloads(v, seen, out);
            }
            Type::Tuple(elems) => {
                for e in elems {
                    collect_task_payloads(e, seen, out);
                }
            }
            Type::Fn {
                params,
                return_type,
            } => {
                for p in params {
                    collect_task_payloads(p, seen, out);
                }
                collect_task_payloads(return_type, seen, out);
            }
            _ => {}
        }
    }
    let mut all_tys: Vec<&Type> = Vec::new();
    let mut expr_keys: Vec<_> = checked.expr_types.keys().copied().collect();
    expr_keys.sort_by_key(|id| id.0);
    for k in expr_keys {
        all_tys.push(&checked.expr_types[&k]);
    }
    let mut sym_keys: Vec<_> = checked.symbol_types.keys().copied().collect();
    sym_keys.sort_by_key(|id| id.0);
    for k in sym_keys {
        all_tys.push(&checked.symbol_types[&k]);
    }
    let mut sig_keys: Vec<_> = checked.fn_signatures.keys().cloned().collect();
    sig_keys.sort();
    for k in sig_keys {
        let sig = &checked.fn_signatures[&k];
        for p in &sig.params {
            all_tys.push(p);
        }
        all_tys.push(&sig.return_type);
    }
    for ty in all_tys {
        collect_task_payloads(ty, &mut seen_task_payloads, &mut task_payloads);
    }
    for (t_key, t_velo) in task_payloads {
        let ir_t = IrType::from_velo_type(&t_velo, &struct_ids, &enum_ids);
        let work_fn_ty = IrType::Fn {
            params: vec![IrType::CancelToken],
            return_type: Box::new(IrType::Result(
                Box::new(ir_t.clone()),
                Box::new(IrType::Error),
            )),
        };
        let cleanup_fn_ty = IrType::Fn {
            params: vec![],
            return_type: Box::new(IrType::Result(
                Box::new(IrType::Unit),
                Box::new(IrType::Error),
            )),
        };
        let g_name = format!("__TaskGroup__{t_key}");
        let g_sid = StructId(structs.len() as u32);
        struct_ids.insert(g_name.clone(), g_sid);
        structs.push(IrStructDef {
            id: g_sid,
            name: g_name,
            fields: vec![
                ("policy".to_string(), IrType::I64),
                ("token".to_string(), IrType::CancelToken),
                ("works".to_string(), IrType::Vec(Box::new(work_fn_ty))),
                (
                    "cleanups".to_string(),
                    IrType::Vec(Box::new(IrType::Option(Box::new(cleanup_fn_ty)))),
                ),
            ],
            is_repr_c: false,
        });

        let r_name = format!("__TaskReport__{t_key}");
        let r_sid = StructId(structs.len() as u32);
        struct_ids.insert(r_name.clone(), r_sid);
        structs.push(IrStructDef {
            id: r_sid,
            name: r_name,
            fields: vec![
                ("policy".to_string(), IrType::I64),
                ("values".to_string(), IrType::Vec(Box::new(ir_t))),
                (
                    "primary_err".to_string(),
                    IrType::Option(Box::new(IrType::Error)),
                ),
                (
                    "secondary_errs".to_string(),
                    IrType::Vec(Box::new(IrType::Error)),
                ),
                ("completed".to_string(), IrType::I64),
                ("cancelled".to_string(), IrType::I64),
                ("cleanups_ran".to_string(), IrType::I64),
            ],
            is_repr_c: false,
        });
    }

    let mut extern_functions = Vec::new();
    let mut extern_fn_ids: HashMap<String, ExternFuncId> = HashMap::new();
    for item in &program.items {
        if let ast::Item::ExternBlock(blk) = item {
            for ef in &blk.functions {
                if let Some(sig) = checked.extern_fns.get(&ef.name.name) {
                    let id = ExternFuncId(extern_functions.len() as u32);
                    extern_fn_ids.insert(ef.name.name.clone(), id);
                    let params = ef
                        .params
                        .iter()
                        .zip(sig.params.iter())
                        .map(|(p, ty)| {
                            (
                                p.name.name.clone(),
                                IrType::from_velo_type(ty, &struct_ids, &enum_ids),
                            )
                        })
                        .collect();
                    let return_type =
                        IrType::from_velo_type(&sig.return_type, &struct_ids, &enum_ids);
                    let link_name = ef
                        .link_name
                        .clone()
                        .unwrap_or_else(|| ef.name.name.clone());
                    extern_functions.push(IrExternFunction {
                        id,
                        is_pub: ef.is_pub,
                        name: ef.name.name.clone(),
                        link_name,
                        abi: blk.abi.clone(),
                        params,
                        return_type,
                        span: ef.span,
                    });
                }
            }
        }
    }

    let mut module = IrModule {
        ir_version: VELO_IR_VERSION,
        name: module_name.into(),
        strings: Vec::new(),
        structs,
        enums,
        extern_functions,
        functions: Vec::new(),
        entry: None,
    };

    // Assign FuncIds deterministically to all top-level functions and all `impl` methods,
    // pre-reserving slots so closures/thunks synthesized during lowering append cleanly.
    let mut fn_ids: HashMap<String, FuncId> = HashMap::new();
    for item in &program.items {
        match item {
            ast::Item::Function(f) => {
                let id = FuncId(fn_ids.len() as u32);
                fn_ids.insert(f.name.name.clone(), id);
                if f.name.name == "main" {
                    module.entry = Some(id);
                }
                module.functions.push(IrFunction {
                    id,
                    is_pub: false,
                    extern_abi: None,
                    link_name: None,
                    name: f.name.name.clone(),
                    params: Vec::new(),
                    return_type: IrType::Unit,
                    effects: Vec::new(),
                    locals: Vec::new(),
                    blocks: Vec::new(),
                });
            }
            ast::Item::Impl(imp) => {
                for m in &imp.methods {
                    let canonical = format!("{}::{}", imp.target.name, m.name.name);
                    if checked.fn_signatures.contains_key(&canonical) {
                        let id = FuncId(fn_ids.len() as u32);
                        fn_ids.insert(canonical.clone(), id);
                        module.functions.push(IrFunction {
                            id,
                            is_pub: false,
                            extern_abi: None,
                            link_name: None,
                            name: canonical,
                            params: Vec::new(),
                            return_type: IrType::Unit,
                            effects: Vec::new(),
                            locals: Vec::new(),
                            blocks: Vec::new(),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    let mut const_exprs: HashMap<SymbolId, &ast::Expr> = HashMap::new();
    for item in &program.items {
        if let ast::Item::Const(c) = item
            && let Some(&sym_id) = resolution.node_symbols.get(&c.id)
        {
            const_exprs.insert(sym_id, &c.value);
        }
    }

    let mut fn_thunks: HashMap<FuncId, FuncId> = HashMap::new();
    for item in &program.items {
        match item {
            ast::Item::Function(f) => {
                let func_id = fn_ids[&f.name.name];
                lower_one_function(
                    &mut module,
                    func_id,
                    &f.name.name,
                    f,
                    resolution,
                    checked,
                    &struct_ids,
                    &enum_ids,
                    &fn_ids,
                    &extern_fn_ids,
                    &const_exprs,
                    &mut fn_thunks,
                );
            }
            ast::Item::Impl(imp) => {
                for m in &imp.methods {
                    let canonical = format!("{}::{}", imp.target.name, m.name.name);
                    if let Some(&func_id) = fn_ids.get(&canonical) {
                        lower_one_function(
                            &mut module,
                            func_id,
                            &canonical,
                            m,
                            resolution,
                            checked,
                            &struct_ids,
                            &enum_ids,
                            &fn_ids,
                            &extern_fn_ids,
                            &const_exprs,
                            &mut fn_thunks,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    for f in &mut module.functions {
        adopt_fresh_bytes(f);
    }
    module
}

/// `String::from_utf8` copies the bytes unless nothing else can reach them: a value just created, or
/// a variable that only received such values, and that is not used again because it was moved
/// (VELO-SPEC-050).
fn adopt_fresh_bytes(f: &mut IrFunction) {
    let insts = || f.blocks.iter().flat_map(|bb| &bb.instructions);
    if !insts().any(|i| matches!(i.kind, InstKind::StrFromUtf8(_))) {
        return;
    }
    let defs: HashMap<ValueId, &InstKind> = insts().map(|i| (i.result, &i.kind)).collect();
    let created = |mut v: ValueId| {
        // `f()?` and `f().unwrap()` hold the only copy of what `f` created.
        while let Some(InstKind::ResultUnwrap(x) | InstKind::OptionUnwrap(x)) = defs.get(&v) {
            v = *x;
        }
        matches!(
            defs.get(&v),
            Some(
                InstKind::Call { .. }
                    | InstKind::VecNew(_)
                    | InstKind::VecCopy(_)
                    | InstKind::StrAsBytes(_)
                    | InstKind::FsReadBytes(_)
                    | InstKind::IoReadLineBytes
                    | InstKind::CryptoRandomBytes(_)
            )
        )
    };
    let adopted: HashSet<ValueId> = insts()
        .filter(|i| match i.kind {
            InstKind::StrFromUtf8(v) => match defs.get(&v) {
                Some(InstKind::LocalGet(l)) => {
                    let mut sets = insts().filter_map(|i| match i.kind {
                        InstKind::LocalSet(to, v) if to == *l => Some(v),
                        _ => None,
                    });
                    f.locals[l.0 as usize].ty == IrType::Vec(Box::new(IrType::U8)) && sets.all(created)
                }
                _ => created(v),
            },
            _ => false,
        })
        .map(|i| i.result)
        .collect();
    for i in f.blocks.iter_mut().flat_map(|bb| &mut bb.instructions) {
        if let InstKind::StrFromUtf8(v) = i.kind
            && adopted.contains(&i.result)
        {
            i.kind = InstKind::Sys { op: SysOp::StrAdopt, args: vec![v] };
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_one_function(
    module: &mut IrModule,
    func_id: FuncId,
    canonical_name: &str,
    f: &ast::FunctionDecl,
    resolution: &Resolution,
    checked: &CheckedProgram,
    struct_ids: &HashMap<String, StructId>,
    enum_ids: &HashMap<String, EnumId>,
    fn_ids: &HashMap<String, FuncId>,
    extern_fn_ids: &HashMap<String, ExternFuncId>,
    const_exprs: &HashMap<SymbolId, &ast::Expr>,
    fn_thunks: &mut HashMap<FuncId, FuncId>,
) {
    let sig = &checked.fn_signatures[canonical_name];
    let ret_ty = IrType::from_velo_type(&sig.return_type, struct_ids, enum_ids);
    let mut builder = FnLowerer {
        module,
        resolution,
        checked,
        struct_ids,
        enum_ids,
        fn_ids,
        extern_fn_ids,
        const_exprs,
        fn_thunks,
        fn_return_ty: ret_ty.clone(),
        locals: Vec::new(),
        sym_to_local: HashMap::new(),
        blocks: Vec::new(),
        current_bb: BlockId(0),
        next_val: 0,
        loop_stack: Vec::new(),
    };
    builder.new_block(); // bb0
    let params: Vec<(String, IrType)> = f
        .params
        .iter()
        .zip(sig.params.iter())
        .enumerate()
        .map(|(idx, (p, ty))| {
            let ir_ty = IrType::from_velo_type(ty, struct_ids, enum_ids);
            let local_id =
                builder.alloc_local(p.name.name.clone(), ir_ty.clone(), false, true, p.span);
            if let Some(&sym_id) = resolution.node_symbols.get(&p.id) {
                builder.sym_to_local.insert(sym_id, local_id);
            }
            let pv = builder.emit(ir_ty.clone(), InstKind::ParamGet(idx as u32), p.span);
            builder.emit(IrType::Unit, InstKind::LocalSet(local_id, pv), p.span);
            (p.name.name.clone(), ir_ty)
        })
        .collect();

    let tail_val = builder.lower_block(&f.body);
    if !builder.is_current_terminated() {
        let rv = if ret_ty == IrType::Unit {
            builder.emit(IrType::Unit, InstKind::ConstUnit, f.body.span)
        } else {
            tail_val
        };
        builder.terminate(Terminator::Return(rv));
    }

    let locals = builder.locals;
    let blocks = builder.blocks;
    module.functions[func_id.0 as usize] = IrFunction {
        id: func_id,
        is_pub: f.is_pub && !canonical_name.contains("::"),
        extern_abi: f.extern_abi.as_ref().map(|(abi, _)| abi.clone()),
        link_name: f.link_name.clone(),
        name: canonical_name.to_string(),
        params,
        return_type: ret_ty,
        effects: sig.effects.clone(),
        locals,
        blocks,
    };
}

struct FnLowerer<'a> {
    module: &'a mut IrModule,
    resolution: &'a Resolution,
    checked: &'a CheckedProgram,
    struct_ids: &'a HashMap<String, StructId>,
    enum_ids: &'a HashMap<String, EnumId>,
    fn_ids: &'a HashMap<String, FuncId>,
    extern_fn_ids: &'a HashMap<String, ExternFuncId>,
    const_exprs: &'a HashMap<SymbolId, &'a ast::Expr>,
    fn_thunks: &'a mut HashMap<FuncId, FuncId>,
    fn_return_ty: IrType,
    locals: Vec<IrLocal>,
    sym_to_local: HashMap<SymbolId, LocalId>,
    blocks: Vec<BasicBlock>,
    current_bb: BlockId,
    next_val: u32,
    loop_stack: Vec<(BlockId, BlockId)>, // (continue_bb, break_bb)
}

impl<'a> FnLowerer<'a> {
    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            id,
            instructions: Vec::new(),
            terminator: None,
        });
        id
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.current_bb = bb;
    }

    fn is_current_terminated(&self) -> bool {
        self.blocks[self.current_bb.0 as usize].terminator.is_some()
    }

    fn terminate(&mut self, term: Terminator) {
        let bb = &mut self.blocks[self.current_bb.0 as usize];
        if bb.terminator.is_none() {
            bb.terminator = Some(term);
        }
    }

    fn alloc_local(
        &mut self,
        name: String,
        ty: IrType,
        mutable: bool,
        is_param: bool,
        span: Span,
    ) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(IrLocal {
            id,
            name,
            ty,
            mutable,
            is_param,
            span,
        });
        id
    }

    fn emit(&mut self, ty: IrType, kind: InstKind, span: Span) -> ValueId {
        let id = ValueId(self.next_val);
        self.next_val += 1;
        self.blocks[self.current_bb.0 as usize]
            .instructions
            .push(Instruction {
                result: id,
                ty,
                kind,
                span,
            });
        id
    }

    fn expr_ir_type(&self, id: ast::NodeId) -> IrType {
        self.checked
            .expr_types
            .get(&id)
            .map(|t| IrType::from_velo_type(t, self.struct_ids, self.enum_ids))
            .unwrap_or(IrType::Unit)
    }

    fn resolve_field_index(&self, base_ty: &IrType, field_name: &str) -> u32 {
        let deref = match base_ty {
            IrType::Ref { inner, .. } => inner.as_ref(),
            other => other,
        };
        if let IrType::Struct(sid) = deref
            && let Some(def) = self.module.structs.get(sid.0 as usize)
            && let Some(pos) = def.fields.iter().position(|(n, _)| n == field_name)
        {
            return pos as u32;
        }
        0
    }

    /// Resolves a place expression (`x`, `x.a`, `x.0.b`) into `(root_local, field_indices)`.
    fn resolve_place_expr(&self, expr: &ast::Expr) -> Option<(LocalId, Vec<u32>)> {
        let mut rev_path = Vec::new();
        let mut cur = expr;
        loop {
            match &cur.kind {
                ast::ExprKind::Path { segments, .. } if segments.len() == 1 => {
                    let sym_id = *self.resolution.node_symbols.get(&cur.id)?;
                    let local_id = *self.sym_to_local.get(&sym_id)?;
                    rev_path.reverse();
                    return Some((local_id, rev_path));
                }
                ast::ExprKind::Field { receiver, field } => {
                    let recv_ty = self.expr_ir_type(receiver.id);
                    let idx = self.resolve_field_index(&recv_ty, &field.name);
                    rev_path.push(idx);
                    cur = receiver;
                }
                ast::ExprKind::TupleIndex {
                    receiver, index, ..
                } => {
                    rev_path.push(*index as u32);
                    cur = receiver;
                }
                _ => return None,
            }
        }
    }

    fn resolve_assign_steps(&self, root_ty: &IrType, steps: &[ast::FieldStep]) -> Vec<u32> {
        let mut cur_ty = root_ty.clone();
        let mut path = Vec::with_capacity(steps.len());
        for step in steps {
            let idx = match step {
                ast::FieldStep::Named(field) => self.resolve_field_index(&cur_ty, &field.name),
                ast::FieldStep::Index(i, _) => *i as u32,
            };
            path.push(idx);
            if let Some(next_ty) = self.module.field_type_at(&cur_ty, idx) {
                cur_ty = next_ty;
            }
        }
        path
    }

    fn lower_block(&mut self, block: &ast::Block) -> ValueId {
        for stmt in &block.stmts {
            if self.is_current_terminated() {
                break;
            }
            self.lower_stmt(stmt);
        }
        if let Some(tail) = &block.tail
            && !self.is_current_terminated()
        {
            return self.lower_expr(tail);
        }
        self.emit(IrType::Unit, InstKind::ConstUnit, block.span)
    }

    fn lower_stmt(&mut self, stmt: &ast::Stmt) {
        match &stmt.kind {
            ast::StmtKind::Let {
                mutable,
                name,
                init,
                ..
            } => {
                let val = self.lower_expr(init);
                if let Some(ident) = name
                    && let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id)
                {
                    let ty = self
                        .checked
                        .symbol_types
                        .get(&sym_id)
                        .map(|t| IrType::from_velo_type(t, self.struct_ids, self.enum_ids))
                        .unwrap_or_else(|| self.expr_ir_type(init.id));
                    let local_id = self.alloc_local(ident.name.clone(), ty, *mutable, false, ident.span);
                    self.sym_to_local.insert(sym_id, local_id);
                    self.emit(IrType::Unit, InstKind::LocalSet(local_id, val), stmt.span);
                }
            }
            ast::StmtKind::Assign { target, value } => {
                if let ast::AssignTarget::Index { index, .. } = target {
                    let idx_v = self.lower_expr(index);
                    let val = self.lower_expr(value);
                    if let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id)
                        && let Some(&local_id) = self.sym_to_local.get(&sym_id)
                    {
                        let inner_ty = match &self.locals[local_id.0 as usize].ty {
                            IrType::Ref { inner, .. } => inner.as_ref().clone(),
                            other => other.clone(),
                        };
                        let is_mut_slice = matches!(inner_ty, IrType::MutSlice(_));
                        let col_ref = self.emit(
                            IrType::Ref {
                                mutable: true,
                                inner: Box::new(inner_ty),
                            },
                            InstKind::Borrow {
                                local: local_id,
                                mutable: true,
                            },
                            stmt.span,
                        );
                        if is_mut_slice {
                            self.emit(
                                IrType::Unit,
                                InstKind::SliceSet {
                                    slice: col_ref,
                                    index: idx_v,
                                    value: val,
                                },
                                stmt.span,
                            );
                        } else {
                            self.emit(
                                IrType::Unit,
                                InstKind::VecSet {
                                    vec: col_ref,
                                    index: idx_v,
                                    value: val,
                                },
                                stmt.span,
                            );
                        }
                    }
                    return;
                }
                let val = self.lower_expr(value);
                if let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id)
                    && let Some(&local_id) = self.sym_to_local.get(&sym_id)
                {
                    match target {
                        ast::AssignTarget::Var(_) => {
                            self.emit(IrType::Unit, InstKind::LocalSet(local_id, val), stmt.span);
                        }
                        ast::AssignTarget::Field { steps, .. } => {
                            let root_ty = self.locals[local_id.0 as usize].ty.clone();
                            let path = self.resolve_assign_steps(&root_ty, steps);
                            self.emit(
                                IrType::Unit,
                                InstKind::FieldSet {
                                    local: local_id,
                                    path,
                                    value: val,
                                },
                                stmt.span,
                            );
                        }
                        ast::AssignTarget::Index { .. } => unreachable!(),
                    }
                }
            }
            ast::StmtKind::Return(expr) => {
                let val = match expr {
                    Some(e) => self.lower_expr(e),
                    None => self.emit(IrType::Unit, InstKind::ConstUnit, stmt.span),
                };
                self.terminate(Terminator::Return(val));
            }
            ast::StmtKind::Discard(expr) | ast::StmtKind::Expr(expr) => {
                let _ = self.lower_expr(expr);
            }
            ast::StmtKind::Assert { cond, message } => {
                let cond_v = self.lower_expr(cond);
                let msg_id = message.as_ref().and_then(|m| match &m.kind {
                    ast::ExprKind::Literal(ast::Literal::String(s)) => {
                        Some(self.module.intern_string(s.clone()))
                    }
                    _ => None,
                });
                self.emit(
                    IrType::Unit,
                    InstKind::Assert {
                        cond: cond_v,
                        msg: msg_id,
                    },
                    stmt.span,
                );
            }
            ast::StmtKind::While { cond, body } => {
                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.terminate(Terminator::Jump(header_bb));

                self.switch_to(header_bb);
                let c = self.lower_expr(cond);
                self.terminate(Terminator::Branch {
                    cond: c,
                    then_bb: body_bb,
                    else_bb: exit_bb,
                });

                self.loop_stack.push((header_bb, exit_bb));
                self.switch_to(body_bb);
                let _ = self.lower_block(body);
                if !self.is_current_terminated() {
                    self.terminate(Terminator::Jump(header_bb));
                }
                self.loop_stack.pop();

                self.switch_to(exit_bb);
            }
            ast::StmtKind::For { var, iter, body } => match iter {
                ast::ForIter::Range { start, end } => {
                    let start_v = self.lower_expr(start);
                    let end_v = self.lower_expr(end);
                    let cur_local =
                        self.alloc_local("__for_i".to_string(), IrType::I64, true, false, stmt.span);
                    let lim_local = self.alloc_local(
                        "__for_end".to_string(),
                        IrType::I64,
                        false,
                        false,
                        stmt.span,
                    );
                    self.emit(IrType::Unit, InstKind::LocalSet(cur_local, start_v), start.span);
                    self.emit(IrType::Unit, InstKind::LocalSet(lim_local, end_v), end.span);

                    let header_bb = self.new_block();
                    let body_bb = self.new_block();
                    let step_bb = self.new_block();
                    let exit_bb = self.new_block();
                    self.terminate(Terminator::Jump(header_bb));

                    self.switch_to(header_bb);
                    let cur = self.emit(IrType::I64, InstKind::LocalGet(cur_local), stmt.span);
                    let lim = self.emit(IrType::I64, InstKind::LocalGet(lim_local), stmt.span);
                    let cond =
                        self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, cur, lim), stmt.span);
                    self.terminate(Terminator::Branch {
                        cond,
                        then_bb: body_bb,
                        else_bb: exit_bb,
                    });

                    self.switch_to(body_bb);
                    if let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id) {
                        let var_local =
                            self.alloc_local(var.name.clone(), IrType::I64, false, false, var.span);
                        self.sym_to_local.insert(sym_id, var_local);
                        let cv = self.emit(IrType::I64, InstKind::LocalGet(cur_local), var.span);
                        self.emit(IrType::Unit, InstKind::LocalSet(var_local, cv), var.span);
                    }
                    self.loop_stack.push((step_bb, exit_bb));
                    let _ = self.lower_block(body);
                    if !self.is_current_terminated() {
                        self.terminate(Terminator::Jump(step_bb));
                    }
                    self.loop_stack.pop();

                    self.switch_to(step_bb);
                    let cur2 = self.emit(IrType::I64, InstKind::LocalGet(cur_local), stmt.span);
                    let one = self.emit(IrType::I64, InstKind::ConstInt(1), stmt.span);
                    let next = self.emit(IrType::I64, InstKind::IntAdd(cur2, one), stmt.span);
                    self.emit(IrType::Unit, InstKind::LocalSet(cur_local, next), stmt.span);
                    self.terminate(Terminator::Jump(header_bb));

                    self.switch_to(exit_bb);
                }
                ast::ForIter::Collection(col) => {
                    let raw_col_ty = self.expr_ir_type(col.id);
                    let deref_col_ty = match &raw_col_ty {
                        IrType::Ref { inner, .. } => inner.as_ref().clone(),
                        other => other.clone(),
                    };
                    let is_slice = matches!(deref_col_ty, IrType::Slice(_) | IrType::MutSlice(_));
                    let is_hashset = matches!(deref_col_ty, IrType::HashMap(_, _));
                    let elem_ty = match deref_col_ty {
                        IrType::Slice(e) | IrType::MutSlice(e) | IrType::Vec(e) => *e,
                        IrType::HashMap(k, _) => *k,
                        _ => IrType::Unit,
                    };
                    let col_val = if matches!(raw_col_ty, IrType::Slice(_)) {
                        self.lower_expr(col)
                    } else if is_hashset {
                        let set_ref = self.lower_borrowed_base(col);
                        self.emit(
                            IrType::Vec(Box::new(elem_ty.clone())),
                            InstKind::MapKeys(set_ref),
                            col.span,
                        )
                    } else {
                        self.lower_borrowed_base(col)
                    };
                    let len_v = if is_slice {
                        self.emit(IrType::I64, InstKind::SliceLen(col_val), col.span)
                    } else {
                        self.emit(IrType::I64, InstKind::VecLen(col_val), col.span)
                    };
                    let idx_local = self.alloc_local(
                        "__for_idx".to_string(),
                        IrType::I64,
                        true,
                        false,
                        stmt.span,
                    );
                    let len_local = self.alloc_local(
                        "__for_len".to_string(),
                        IrType::I64,
                        false,
                        false,
                        stmt.span,
                    );
                    let zero = self.emit(IrType::I64, InstKind::ConstInt(0), stmt.span);
                    self.emit(IrType::Unit, InstKind::LocalSet(idx_local, zero), stmt.span);
                    self.emit(IrType::Unit, InstKind::LocalSet(len_local, len_v), stmt.span);

                    let header_bb = self.new_block();
                    let body_bb = self.new_block();
                    let step_bb = self.new_block();
                    let exit_bb = self.new_block();
                    self.terminate(Terminator::Jump(header_bb));

                    self.switch_to(header_bb);
                    let idx_v = self.emit(IrType::I64, InstKind::LocalGet(idx_local), stmt.span);
                    let lim_v = self.emit(IrType::I64, InstKind::LocalGet(len_local), stmt.span);
                    let cond = self.emit(
                        IrType::Bool,
                        InstKind::IntCmp(CmpOp::Lt, idx_v, lim_v),
                        stmt.span,
                    );
                    self.terminate(Terminator::Branch {
                        cond,
                        then_bb: body_bb,
                        else_bb: exit_bb,
                    });

                    self.switch_to(body_bb);
                    let cur_idx = self.emit(IrType::I64, InstKind::LocalGet(idx_local), var.span);
                    let elem_v = if is_slice {
                        self.emit(
                            elem_ty.clone(),
                            InstKind::SliceGet {
                                slice: col_val,
                                index: cur_idx,
                            },
                            var.span,
                        )
                    } else {
                        self.emit(
                            elem_ty.clone(),
                            InstKind::VecGet {
                                vec: col_val,
                                index: cur_idx,
                            },
                            var.span,
                        )
                    };
                    if let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id) {
                        let var_local = self.alloc_local(
                            var.name.clone(),
                            elem_ty,
                            false,
                            false,
                            var.span,
                        );
                        self.sym_to_local.insert(sym_id, var_local);
                        self.emit(IrType::Unit, InstKind::LocalSet(var_local, elem_v), var.span);
                    }
                    self.loop_stack.push((step_bb, exit_bb));
                    let _ = self.lower_block(body);
                    if !self.is_current_terminated() {
                        self.terminate(Terminator::Jump(step_bb));
                    }
                    self.loop_stack.pop();

                    self.switch_to(step_bb);
                    let idx2 = self.emit(IrType::I64, InstKind::LocalGet(idx_local), stmt.span);
                    let one = self.emit(IrType::I64, InstKind::ConstInt(1), stmt.span);
                    let next = self.emit(IrType::I64, InstKind::IntAdd(idx2, one), stmt.span);
                    self.emit(IrType::Unit, InstKind::LocalSet(idx_local, next), stmt.span);
                    self.terminate(Terminator::Jump(header_bb));

                    self.switch_to(exit_bb);
                }
            },
            ast::StmtKind::Break => {
                if let Some(&(_, break_bb)) = self.loop_stack.last() {
                    self.terminate(Terminator::Jump(break_bb));
                }
            }
            ast::StmtKind::Continue => {
                if let Some(&(cont_bb, _)) = self.loop_stack.last() {
                    self.terminate(Terminator::Jump(cont_bb));
                }
            }
        }
    }

    fn lower_expr(&mut self, expr: &ast::Expr) -> ValueId {
        let ir_ty = self.expr_ir_type(expr.id);
        match &expr.kind {
            ast::ExprKind::Error => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
            ast::ExprKind::Literal(lit) => match lit {
                ast::Literal::Unit => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                ast::Literal::Bool(b) => self.emit(IrType::Bool, InstKind::ConstBool(*b), expr.span),
                ast::Literal::Int { raw, radix, .. } => {
                    let v = i128::from_str_radix(raw, *radix).unwrap_or(0) as i64;
                    let ty = if ir_ty.is_int() { ir_ty } else { IrType::I64 };
                    self.emit(ty, InstKind::ConstInt(v), expr.span)
                }
                ast::Literal::Decimal(raw) => {
                    let d = Decimal::parse_str(raw).unwrap_or(Decimal::ZERO);
                    self.emit(ir_ty, InstKind::ConstDecimal(d), expr.span)
                }
                ast::Literal::Float32(raw) | ast::Literal::Float64(raw) => {
                    let f: f64 = raw.parse().unwrap_or(0.0);
                    self.emit(IrType::F64, InstKind::ConstFloat64(f.to_bits()), expr.span)
                }
                ast::Literal::String(s) => {
                    let sid = self.module.intern_string(s.clone());
                    self.emit(IrType::String, InstKind::ConstString(sid), expr.span)
                }
            },
            ast::ExprKind::Path { segments, .. } => {
                if segments.len() == 2 && segments[0].name == "RoundingMode" {
                    let mode =
                        RoundingMode::from_name(&segments[1].name).unwrap_or(RoundingMode::HalfEven);
                    return self.emit(
                        IrType::RoundingMode,
                        InstKind::ConstRoundingMode(mode),
                        expr.span,
                    );
                }
                if segments.len() == 2
                    && segments[0].name == "DecimalError"
                    && let Some(e) = DecimalError::from_name(&segments[1].name)
                {
                    return self.emit(
                        IrType::DecimalError,
                        InstKind::ConstError(e.to_abi_status() as i32),
                        expr.span,
                    );
                }
                if let Some((ename, v_idx)) = self.checked.resolved_enum_variants.get(&expr.id) {
                    let enum_id = self.enum_ids[ename];
                    return self.emit(
                        IrType::Enum(enum_id),
                        InstKind::EnumNew {
                            enum_id,
                            variant: *v_idx,
                            fields: Vec::new(),
                        },
                        expr.span,
                    );
                }
                if segments.len() == 1 && segments[0].name == "None" {
                    return self.emit(ir_ty, InstKind::MakeNone, expr.span);
                }
                if let Some(&sym_id) = self.resolution.node_symbols.get(&expr.id) {
                    if let Some(&local_id) = self.sym_to_local.get(&sym_id) {
                        let ty = self.locals[local_id.0 as usize].ty.clone();
                        return self.emit(ty, InstKind::LocalGet(local_id), expr.span);
                    }
                    if let Some(&const_expr) = self.const_exprs.get(&sym_id) {
                        return self.lower_expr(const_expr);
                    }
                    // Named function used as a first-class `fn(...) -> ...` value (VELO-SPEC-016)
                    if segments.len() == 1
                        && let Some(&target_fid) = self.fn_ids.get(&segments[0].name)
                        && matches!(ir_ty, IrType::Fn { .. })
                    {
                        let thunk_fid = self.get_or_create_fn_thunk(target_fid, &ir_ty, expr.span);
                        return self.emit(
                            ir_ty,
                            InstKind::MakeClosure {
                                func: thunk_fid,
                                env: None,
                            },
                            expr.span,
                        );
                    }
                }
                self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
            }
            ast::ExprKind::Unary { op, operand } => {
                match op {
                    ast::UnaryOp::Ref | ast::UnaryOp::RefMut => {
                        let mutable = *op == ast::UnaryOp::RefMut;
                        if let Some((local, path)) = self.resolve_place_expr(operand) {
                            if path.is_empty() {
                                return self.emit(
                                    ir_ty,
                                    InstKind::Borrow { local, mutable },
                                    expr.span,
                                );
                            }
                            return self.emit(
                                ir_ty,
                                InstKind::BorrowField {
                                    local,
                                    path,
                                    mutable,
                                },
                                expr.span,
                            );
                        }
                        if let Some(r) = self.lower_element_ref(operand, mutable) {
                            return r;
                        }
                        self.lower_expr(operand)
                    }
                    ast::UnaryOp::Neg => {
                        if let ast::ExprKind::Literal(ast::Literal::Int { raw, radix, .. }) =
                            &operand.kind
                        {
                            let v = i128::from_str_radix(raw, *radix)
                                .ok()
                                .and_then(i128::checked_neg)
                                .unwrap_or(0) as i64;
                            let ty = if ir_ty.is_int() { ir_ty } else { IrType::I64 };
                            return self.emit(ty, InstKind::ConstInt(v), expr.span);
                        }
                        let v = self.lower_expr(operand);
                        let op_ty = self.expr_ir_type(operand.id);
                        if op_ty.is_decimal_like() {
                            self.emit(op_ty, InstKind::DecNeg(v), expr.span)
                        } else if op_ty == IrType::F64 {
                            self.emit(IrType::F64, InstKind::FloatNeg(v), expr.span)
                        } else {
                            self.emit(op_ty, InstKind::IntNeg(v), expr.span)
                        }
                    }
                    ast::UnaryOp::BitNot => {
                        let v = self.lower_expr(operand);
                        let op_ty = self.expr_ir_type(operand.id);
                        self.emit(op_ty, InstKind::IntBitNot(v), expr.span)
                    }
                    ast::UnaryOp::Not => {
                        let v = self.lower_expr(operand);
                        self.emit(IrType::Bool, InstKind::BoolNot(v), expr.span)
                    }
                    ast::UnaryOp::Deref => {
                        let op_ty = self.expr_ir_type(operand.id);
                        if matches!(op_ty, IrType::Box(_)) {
                            let b_ref = self.lower_borrowed_base(operand);
                            self.emit(ir_ty, InstKind::BoxGet(b_ref), expr.span)
                        } else {
                            let v = self.lower_expr(operand);
                            self.emit(ir_ty, InstKind::Deref(v), expr.span)
                        }
                    }
                }
            }
            ast::ExprKind::Binary { op, lhs, rhs } => {
                // Short-circuit && and || with strict left-to-right evaluation
                if matches!(op, ast::BinaryOp::And | ast::BinaryOp::Or) {
                    let res_local = self.alloc_local("__sc".to_string(), IrType::Bool, true, false, expr.span);
                    let lhs_v = self.lower_expr(lhs);
                    self.emit(IrType::Unit, InstKind::LocalSet(res_local, lhs_v), lhs.span);
                    let rhs_bb = self.new_block();
                    let join_bb = self.new_block();
                    if *op == ast::BinaryOp::And {
                        self.terminate(Terminator::Branch {
                            cond: lhs_v,
                            then_bb: rhs_bb,
                            else_bb: join_bb,
                        });
                    } else {
                        self.terminate(Terminator::Branch {
                            cond: lhs_v,
                            then_bb: join_bb,
                            else_bb: rhs_bb,
                        });
                    }
                    self.switch_to(rhs_bb);
                    let rhs_v = self.lower_expr(rhs);
                    self.emit(IrType::Unit, InstKind::LocalSet(res_local, rhs_v), rhs.span);
                    self.terminate(Terminator::Jump(join_bb));
                    self.switch_to(join_bb);
                    return self.emit(IrType::Bool, InstKind::LocalGet(res_local), expr.span);
                }

                // String equality and concatenation borrow operands (never move owned Strings!)
                let lhs_ir_ty = self.expr_ir_type(lhs.id);
                if lhs_ir_ty == IrType::String
                    && matches!(op, ast::BinaryOp::Eq | ast::BinaryOp::Ne | ast::BinaryOp::Add)
                {
                    let lv = self.lower_borrowed_base(lhs);
                    let rv = self.lower_borrowed_base(rhs);
                    return match op {
                        ast::BinaryOp::Add => {
                            self.emit(IrType::String, InstKind::StrConcat(lv, rv), expr.span)
                        }
                        ast::BinaryOp::Eq => {
                            self.emit(IrType::Bool, InstKind::StrEq(lv, rv), expr.span)
                        }
                        ast::BinaryOp::Ne => {
                            let eq = self.emit(IrType::Bool, InstKind::StrEq(lv, rv), expr.span);
                            self.emit(IrType::Bool, InstKind::BoolNot(eq), expr.span)
                        }
                        _ => unreachable!(),
                    };
                }

                // STRICT LEFT-TO-RIGHT EVALUATION (VELO-SPEC-003)
                let lv = self.lower_expr(lhs);
                let rv = self.lower_expr(rhs);
                let op_ty = lhs_ir_ty;

                if let IrType::Money(cur) = &op_ty {
                    let la = self.emit(IrType::Decimal, InstKind::MoneyAmount(lv), lhs.span);
                    let ra = self.emit(IrType::Decimal, InstKind::MoneyAmount(rv), rhs.span);
                    return match op {
                        ast::BinaryOp::Add => {
                            let sum = self.emit(IrType::Decimal, InstKind::DecAdd(la, ra), expr.span);
                            self.emit(
                                IrType::Money(cur.clone()),
                                InstKind::MakeMoney {
                                    currency: cur.clone(),
                                    amount: sum,
                                },
                                expr.span,
                            )
                        }
                        ast::BinaryOp::Sub => {
                            let diff = self.emit(IrType::Decimal, InstKind::DecSub(la, ra), expr.span);
                            self.emit(
                                IrType::Money(cur.clone()),
                                InstKind::MakeMoney {
                                    currency: cur.clone(),
                                    amount: diff,
                                },
                                expr.span,
                            )
                        }
                        _ => {
                            let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                            self.emit(IrType::Bool, InstKind::DecCmp(cmp, la, ra), expr.span)
                        }
                    };
                }

                if op_ty.is_decimal_like() {
                    return match op {
                        ast::BinaryOp::Add => self.emit(op_ty, InstKind::DecAdd(lv, rv), expr.span),
                        ast::BinaryOp::Sub => self.emit(op_ty, InstKind::DecSub(lv, rv), expr.span),
                        ast::BinaryOp::Mul => self.emit(op_ty, InstKind::DecMul(lv, rv), expr.span),
                        _ => {
                            let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                            self.emit(IrType::Bool, InstKind::DecCmp(cmp, lv, rv), expr.span)
                        }
                    };
                }

                if op_ty == IrType::F64 {
                    return match op {
                        ast::BinaryOp::Add => self.emit(IrType::F64, InstKind::FloatAdd(lv, rv), expr.span),
                        ast::BinaryOp::Sub => self.emit(IrType::F64, InstKind::FloatSub(lv, rv), expr.span),
                        ast::BinaryOp::Mul => self.emit(IrType::F64, InstKind::FloatMul(lv, rv), expr.span),
                        ast::BinaryOp::Div => self.emit(IrType::F64, InstKind::FloatDiv(lv, rv), expr.span),
                        _ => {
                            let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                            self.emit(IrType::Bool, InstKind::FloatCmp(cmp, lv, rv), expr.span)
                        }
                    };
                }

                if op_ty == IrType::Bool {
                    return match op {
                        ast::BinaryOp::Eq => self.emit(IrType::Bool, InstKind::BoolEq(lv, rv), expr.span),
                        ast::BinaryOp::Ne => self.emit(IrType::Bool, InstKind::BoolNe(lv, rv), expr.span),
                        _ => self.emit(IrType::Bool, InstKind::ConstBool(false), expr.span),
                    };
                }

                if op_ty == IrType::String {
                    return match op {
                        ast::BinaryOp::Eq => self.emit(IrType::Bool, InstKind::StrEq(lv, rv), expr.span),
                        ast::BinaryOp::Ne => {
                            let eq = self.emit(IrType::Bool, InstKind::StrEq(lv, rv), expr.span);
                            self.emit(IrType::Bool, InstKind::BoolNot(eq), expr.span)
                        }
                        _ => self.emit(IrType::Bool, InstKind::ConstBool(false), expr.span),
                    };
                }

                if op_ty == IrType::Error {
                    let lc = self.emit(IrType::I64, InstKind::ErrorCode(lv), expr.span);
                    let rc = self.emit(IrType::I64, InstKind::ErrorCode(rv), expr.span);
                    let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                    return self.emit(IrType::Bool, InstKind::IntCmp(cmp, lc, rc), expr.span);
                }

                // Fixed-width integers (`Int8..Int64`, `UInt8..UInt64`)
                match op {
                    ast::BinaryOp::Add => self.emit(op_ty, InstKind::IntAdd(lv, rv), expr.span),
                    ast::BinaryOp::Sub => self.emit(op_ty, InstKind::IntSub(lv, rv), expr.span),
                    ast::BinaryOp::Mul => self.emit(op_ty, InstKind::IntMul(lv, rv), expr.span),
                    ast::BinaryOp::Div => self.emit(op_ty, InstKind::IntDiv(lv, rv), expr.span),
                    ast::BinaryOp::Rem => self.emit(op_ty, InstKind::IntRem(lv, rv), expr.span),
                    ast::BinaryOp::BitAnd => {
                        self.emit(op_ty, InstKind::IntBitAnd(lv, rv), expr.span)
                    }
                    ast::BinaryOp::BitOr => self.emit(op_ty, InstKind::IntBitOr(lv, rv), expr.span),
                    ast::BinaryOp::BitXor => {
                        self.emit(op_ty, InstKind::IntBitXor(lv, rv), expr.span)
                    }
                    ast::BinaryOp::Shl => self.emit(op_ty, InstKind::IntShl(lv, rv), expr.span),
                    ast::BinaryOp::Shr => self.emit(op_ty, InstKind::IntShr(lv, rv), expr.span),
                    _ => {
                        let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                        self.emit(IrType::Bool, InstKind::IntCmp(cmp, lv, rv), expr.span)
                    }
                }
            }
            ast::ExprKind::Call { callee, args } => {
                // Indirect call through a first-class `fn(...) -> ...` value (callee first, then args left-to-right)
                if matches!(self.checked.expr_types.get(&callee.id), Some(Type::Fn { .. })) {
                    let callee_v = self.lower_expr(callee);
                    let arg_vals: Vec<ValueId> = args.iter().map(|a| self.lower_expr(a)).collect();
                    return self.emit(
                        ir_ty,
                        InstKind::CallIndirect {
                            callee: callee_v,
                            args: arg_vals,
                        },
                        expr.span,
                    );
                }
                // Safe explicit parsing borrows its String argument without moving it (`VELO-SPEC-017`)
                if let ast::ExprKind::Path { segments, .. } = &callee.kind
                    && segments.len() == 2
                    && args.len() == 1
                {
                    match (segments[0].name.as_str(), segments[1].name.as_str()) {
                        ("Decimal", "parse") => {
                            let s_ref = self.lower_borrowed_base(&args[0]);
                            return self.emit(ir_ty, InstKind::DecParse(s_ref), expr.span);
                        }
                        ("Int64", "parse") => {
                            let s_ref = self.lower_borrowed_base(&args[0]);
                            return self.emit(ir_ty, InstKind::Int64Parse(s_ref), expr.span);
                        }
                        _ => {}
                    }
                }
                // Evaluate arguments strictly left-to-right!
                let arg_vals: Vec<ValueId> = args.iter().map(|a| self.lower_expr(a)).collect();
                if let ast::ExprKind::Path { segments, .. } = &callee.kind {
                    if segments.len() == 1 {
                        let name = segments[0].name.as_str();
                        match name {
                            "print" | "println" => {
                                let arg_ty = self.expr_ir_type(args[0].id);
                                let printable_ty = match arg_ty {
                                    IrType::Ref { inner, .. } => *inner,
                                    other => other,
                                };
                                let v = arg_vals[0];
                                return match printable_ty {
                                    IrType::String => self.emit(IrType::Unit, InstKind::PrintStr(v), expr.span),
                                    t if t.is_int() => self.emit(IrType::Unit, InstKind::PrintInt(v), expr.span),
                                    IrType::Bool => self.emit(IrType::Unit, InstKind::PrintBool(v), expr.span),
                                    IrType::Decimal | IrType::DecimalFixed { .. } => {
                                        self.emit(IrType::Unit, InstKind::PrintDec(v), expr.span)
                                    }
                                    IrType::Money(_) => {
                                        let amt = self.emit(IrType::Decimal, InstKind::MoneyAmount(v), expr.span);
                                        self.emit(IrType::Unit, InstKind::PrintDec(amt), expr.span)
                                    }
                                    _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                                };
                            }
                            _ if let Some(op) = SysOp::from_name(name) => {
                                return self.emit(ir_ty, InstKind::Sys { op, args: arg_vals }, expr.span);
                            }
                            "__velo_fs_read_bytes" => {
                                return self.emit(
                                    ir_ty,
                                    InstKind::FsReadBytes(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            "__velo_fs_write_bytes" => {
                                return self.emit(
                                    ir_ty,
                                    InstKind::FsWriteBytes {
                                        path: arg_vals[0],
                                        data: arg_vals[1],
                                    },
                                    expr.span,
                                );
                            }
                            "__velo_fs_exists" => {
                                return self.emit(ir_ty, InstKind::FsExists(arg_vals[0]), expr.span);
                            }
                            "__velo_io_eprint" => {
                                return self.emit(
                                    IrType::Unit,
                                    InstKind::IoEprintStr(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            "__velo_io_read_line_bytes" => {
                                return self.emit(ir_ty, InstKind::IoReadLineBytes, expr.span);
                            }
                            "__velo_env_args" => {
                                return self.emit(ir_ty, InstKind::EnvArgs, expr.span);
                            }
                            "__velo_env_var" => {
                                return self.emit(ir_ty, InstKind::EnvVar(arg_vals[0]), expr.span);
                            }
                            "__velo_process_exit" => {
                                return self.emit(
                                    IrType::Unit,
                                    InstKind::ProcessExit(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            "__velo_clock_now_ms" => {
                                return self.emit(ir_ty, InstKind::ClockNowMs, expr.span);
                            }
                            "__velo_crypto_random_bytes" => {
                                return self.emit(
                                    ir_ty,
                                    InstKind::CryptoRandomBytes(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            "__velo_crypto_zeroize" => {
                                return self.emit(
                                    IrType::Unit,
                                    InstKind::CryptoZeroize(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            "__velo_crypto_ct_eq" => {
                                return self.emit(
                                    IrType::Bool,
                                    InstKind::CryptoCtEq {
                                        a: arg_vals[0],
                                        b: arg_vals[1],
                                    },
                                    expr.span,
                                );
                            }
                            "__velo_crypto_ct_select_u8"
                            | "__velo_crypto_ct_select_i16"
                            | "__velo_crypto_ct_select_u32" => {
                                return self.emit(
                                    ir_ty,
                                    InstKind::CryptoCtSelect {
                                        choice: arg_vals[0],
                                        a: arg_vals[1],
                                        b: arg_vals[2],
                                    },
                                    expr.span,
                                );
                            }
                            "Ok" => {
                                return self.emit(ir_ty, InstKind::MakeOk(arg_vals[0]), expr.span);
                            }
                            "Err" => {
                                return self.emit(ir_ty, InstKind::MakeErr(arg_vals[0]), expr.span);
                            }
                            "Some" => {
                                return self.emit(ir_ty, InstKind::MakeSome(arg_vals[0]), expr.span);
                            }
                            "Error" => {
                                return self.emit(IrType::Error, InstKind::ConstError(1), expr.span);
                            }
                            _ => {
                                if let Some(&fid) = self.fn_ids.get(name) {
                                    return self.emit(
                                        ir_ty,
                                        InstKind::Call {
                                            callee: fid,
                                            args: arg_vals,
                                        },
                                        expr.span,
                                    );
                                }
                                if let Some(&eid) = self.extern_fn_ids.get(name) {
                                    return self.emit(
                                        ir_ty,
                                        InstKind::ExternCall {
                                            callee: eid,
                                            args: arg_vals,
                                        },
                                        expr.span,
                                    );
                                }
                            }
                        }
                    } else if segments.len() == 2 {
                        match (segments[0].name.as_str(), segments[1].name.as_str()) {
                            ("Decimal", "from_i64") => {
                                return self.emit(
                                    IrType::Decimal,
                                    InstKind::DecFromI64(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            ("Vec", "new") | ("Bytes", "new") => {
                                return self.emit(ir_ty, InstKind::VecNew(Vec::new()), expr.span);
                            }
                            ("Box", "new") => {
                                return self.emit(ir_ty, InstKind::BoxNew(arg_vals[0]), expr.span);
                            }
                            ("Arena", "new") => {
                                return self.emit(ir_ty, InstKind::ArenaNew(arg_vals[0]), expr.span);
                            }
                            ("Ptr", "null") | ("Ptr", "null_mut") => {
                                return self.emit(ir_ty, InstKind::PtrNull, expr.span);
                            }
                            ("HashSet", "new") => {
                                return self.emit(ir_ty, InstKind::MapNew, expr.span);
                            }
                            ("String", "from_utf8") => {
                                return self.emit(ir_ty, InstKind::StrFromUtf8(arg_vals[0]), expr.span);
                            }
                            (ty_name, fn_name) if IntType::from_type_name(ty_name).is_some() => {
                                let dst_it = IntType::from_type_name(ty_name).unwrap();
                                let dst_ty = IrType::from_int_type(dst_it);
                                if let Some(src_suf) = fn_name.strip_prefix("from_")
                                    && let Some(src_it) = IntType::from_suffix_str(src_suf)
                                {
                                    let src_ty = IrType::from_int_type(src_it);
                                    return self.emit(
                                        dst_ty.clone(),
                                        InstKind::IntCast {
                                            src: arg_vals[0],
                                            src_ty,
                                            dst_ty,
                                        },
                                        expr.span,
                                    );
                                }
                                if let Some(src_suf) = fn_name.strip_prefix("try_from_")
                                    && let Some(src_it) = IntType::from_suffix_str(src_suf)
                                {
                                    let src_ty = IrType::from_int_type(src_it);
                                    return self.emit(
                                        ir_ty,
                                        InstKind::IntTryCast {
                                            src: arg_vals[0],
                                            src_ty,
                                            dst_ty,
                                        },
                                        expr.span,
                                    );
                                }
                                if let Some((canonical, _)) =
                                    self.checked.resolved_methods.get(&expr.id)
                                    && let Some(&fid) = self.fn_ids.get(canonical)
                                {
                                    return self.emit(
                                        ir_ty,
                                        InstKind::Call {
                                            callee: fid,
                                            args: arg_vals,
                                        },
                                        expr.span,
                                    );
                                }
                            }
                            ("HashMap", "new") => {
                                return self.emit(ir_ty, InstKind::MapNew, expr.span);
                            }
                            ("Error", "from_code") => {
                                return self.emit(
                                    IrType::Error,
                                    InstKind::ErrorFromCode(arg_vals[0]),
                                    expr.span,
                                );
                            }
                            ("Error", "task_cancelled") => {
                                return self.emit(
                                    IrType::Error,
                                    InstKind::ConstError(AbiStatus::TaskCancelled as i32),
                                    expr.span,
                                );
                            }
                            ("Error", "task_failed") => {
                                return self.emit(
                                    IrType::Error,
                                    InstKind::ConstError(AbiStatus::TaskFailed as i32),
                                    expr.span,
                                );
                            }
                            ("TaskGroup", "new") | ("TaskGroup", "collect_all") => {
                                let policy_val = if segments[1].name == "collect_all" { 1 } else { 0 };
                                let IrType::Struct(sid) = ir_ty else {
                                    return self.emit(IrType::Unit, InstKind::ConstUnit, expr.span);
                                };
                                let works_ty = self.module.structs[sid.0 as usize].fields[2].1.clone();
                                let cleanups_ty =
                                    self.module.structs[sid.0 as usize].fields[3].1.clone();
                                let pol = self.emit(
                                    IrType::I64,
                                    InstKind::ConstInt(policy_val),
                                    expr.span,
                                );
                                let tok = self.emit(
                                    IrType::CancelToken,
                                    InstKind::CancelTokenNew,
                                    expr.span,
                                );
                                let works = self.emit(works_ty, InstKind::VecNew(Vec::new()), expr.span);
                                let cleanups =
                                    self.emit(cleanups_ty, InstKind::VecNew(Vec::new()), expr.span);
                                return self.emit(
                                    ir_ty,
                                    InstKind::StructNew {
                                        struct_id: sid,
                                        fields: vec![pol, tok, works, cleanups],
                                    },
                                    expr.span,
                                );
                            }
                            ("Percentage", "new") => {
                                return arg_vals[0];
                            }
                            ("DynamicMoney", "new") => {
                                return self.emit(
                                    IrType::DynamicMoney,
                                    InstKind::MakeDynamicMoney {
                                        currency: arg_vals[0],
                                        amount: arg_vals[1],
                                    },
                                    expr.span,
                                );
                            }
                            ("Money", "new") => {
                                let cur = match &ir_ty {
                                    IrType::Money(c) => c.clone(),
                                    _ => "USD".to_string(),
                                };
                                return self.emit(
                                    IrType::Money(cur.clone()),
                                    InstKind::MakeMoney {
                                        currency: cur,
                                        amount: arg_vals[0],
                                    },
                                    expr.span,
                                );
                            }
                            ("Rate", "new") => {
                                let (from, to) = match &ir_ty {
                                    IrType::Rate { from, to } => (from.clone(), to.clone()),
                                    _ => ("USD".to_string(), "EUR".to_string()),
                                };
                                return self.emit(
                                    IrType::Rate {
                                        from: from.clone(),
                                        to: to.clone(),
                                    },
                                    InstKind::MakeRate {
                                        from,
                                        to,
                                        factor: arg_vals[0],
                                    },
                                    expr.span,
                                );
                            }
                            _ => {
                                if let Some((ename, v_idx)) =
                                    self.checked.resolved_enum_variants.get(&expr.id)
                                {
                                    let enum_id = self.enum_ids[ename];
                                    return self.emit(
                                        IrType::Enum(enum_id),
                                        InstKind::EnumNew {
                                            enum_id,
                                            variant: *v_idx,
                                            fields: arg_vals,
                                        },
                                        expr.span,
                                    );
                                }
                                if let Some((canonical, _)) =
                                    self.checked.resolved_methods.get(&expr.id)
                                    && let Some(&fid) = self.fn_ids.get(canonical)
                                {
                                    return self.emit(
                                        ir_ty,
                                        InstKind::Call {
                                            callee: fid,
                                            args: arg_vals,
                                        },
                                        expr.span,
                                    );
                                }
                            }
                        }
                    }
                }
                self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
            }
            ast::ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                // Inherent `impl` method calls (VELO-SPEC-010): evaluate receiver first, then args left-to-right!
                if let Some((canonical, recv_mode)) =
                    self.checked.resolved_methods.get(&expr.id).cloned()
                    && let Some(&fid) = self.fn_ids.get(&canonical)
                {
                    let recv_v = match recv_mode {
                        MethodReceiver::Value | MethodReceiver::Static => self.lower_expr(receiver),
                        MethodReceiver::Ref | MethodReceiver::RefMut => {
                            let mutable = recv_mode == MethodReceiver::RefMut;
                            let recv_raw_ty = self.expr_ir_type(receiver.id);
                            let recv_is_ref = matches!(recv_raw_ty, IrType::Ref { .. });
                            let inner_ty = match &recv_raw_ty {
                                IrType::Ref { inner, .. } => inner.as_ref().clone(),
                                other => other.clone(),
                            };
                            let ref_ty = IrType::Ref {
                                mutable,
                                inner: Box::new(inner_ty.clone()),
                            };
                            if let Some((local, path)) = self.resolve_place_expr(receiver) {
                                if path.is_empty() {
                                    self.emit(
                                        ref_ty,
                                        InstKind::Borrow { local, mutable },
                                        receiver.span,
                                    )
                                } else {
                                    self.emit(
                                        ref_ty,
                                        InstKind::BorrowField {
                                            local,
                                            path,
                                            mutable,
                                        },
                                        receiver.span,
                                    )
                                }
                            } else if let Some(r) = self.lower_element_ref(receiver, mutable) {
                                r
                            } else if recv_is_ref {
                                // Receiver already evaluates to `&T` or `&mut T` (e.g., `box_val.as_mut().inc()`).
                                let v = self.lower_expr(receiver);
                                if recv_raw_ty == ref_ty {
                                    v
                                } else {
                                    // Reborrow `&mut T` temporary as `&T`.
                                    let tmp = self.alloc_local(
                                        "__tmp_ref".to_string(),
                                        recv_raw_ty,
                                        false,
                                        false,
                                        receiver.span,
                                    );
                                    self.emit(
                                        IrType::Unit,
                                        InstKind::LocalSet(tmp, v),
                                        receiver.span,
                                    );
                                    self.emit(
                                        ref_ty,
                                        InstKind::Borrow {
                                            local: tmp,
                                            mutable,
                                        },
                                        receiver.span,
                                    )
                                }
                            } else {
                                // Temporary rvalue receiver for `&self` (e.g., `Invoice::new(...).total()`)
                                let v = self.lower_expr(receiver);
                                let tmp = self.alloc_local(
                                    "__tmp_recv".to_string(),
                                    inner_ty,
                                    false,
                                    false,
                                    receiver.span,
                                );
                                self.emit(IrType::Unit, InstKind::LocalSet(tmp, v), receiver.span);
                                self.emit(
                                    ref_ty,
                                    InstKind::Borrow {
                                        local: tmp,
                                        mutable,
                                    },
                                    receiver.span,
                                )
                            }
                        }
                    };
                    let mut all_args = Vec::with_capacity(1 + args.len());
                    all_args.push(recv_v);
                    for a in args {
                        all_args.push(self.lower_expr(a));
                    }
                    return self.emit(
                        ir_ty,
                        InstKind::Call {
                            callee: fid,
                            args: all_args,
                        },
                        expr.span,
                    );
                }

                // Builtin methods on Vec, String, Percentage, and DynamicMoney (borrow receiver!)
                let recv_velo_ty = self.checked.expr_types.get(&receiver.id).cloned();
                let deref_velo_ty = match &recv_velo_ty {
                    Some(Type::Ref { inner, .. }) => Some(inner.as_ref().clone()),
                    other => other.clone(),
                };
                if method.name == "clone" {
                    return self.lower_clone_call(receiver, expr.span);
                }
                if method.name == "to_string"
                    && matches!(deref_velo_ty, Some(Type::Int(_) | Type::Bool | Type::Decimal))
                {
                    let mut v = self.lower_expr(receiver);
                    if let IrType::Ref { inner, .. } = self.expr_ir_type(receiver.id) {
                        v = self.emit(*inner, InstKind::Deref(v), receiver.span);
                    }
                    return self.emit(IrType::String, InstKind::ToStr(v), expr.span);
                }
                match deref_velo_ty {
                    Some(Type::Vec(_)) | Some(Type::Slice(_)) | Some(Type::MutSlice(_)) => {
                        let is_immut_slice = matches!(deref_velo_ty, Some(Type::Slice(_)));
                        let is_mut_slice = matches!(deref_velo_ty, Some(Type::MutSlice(_)));
                        let is_slice = is_immut_slice || is_mut_slice;
                        let needs_mut = matches!(
                            method.name.as_str(),
                            "push" | "pop" | "as_mut_slice" | "slice_mut" | "swap" | "as_mut_ptr"
                        );
                        let col_val = if is_immut_slice {
                            self.lower_expr(receiver)
                        } else if needs_mut {
                            self.lower_mut_borrowed_base(receiver)
                        } else {
                            self.lower_borrowed_base(receiver)
                        };
                        let arg_vals: Vec<ValueId> =
                            args.iter().map(|a| self.lower_expr(a)).collect();
                        let elem_ir_ty = match &deref_velo_ty {
                            Some(Type::Vec(e)) | Some(Type::Slice(e)) | Some(Type::MutSlice(e)) => {
                                IrType::from_velo_type(e, self.struct_ids, self.enum_ids)
                            }
                            _ => IrType::Unit,
                        };
                        return match method.name.as_str() {
                            "len" => {
                                if is_slice {
                                    self.emit(IrType::I64, InstKind::SliceLen(col_val), expr.span)
                                } else {
                                    self.emit(IrType::I64, InstKind::VecLen(col_val), expr.span)
                                }
                            }
                            "is_empty" => {
                                let len = if is_slice {
                                    self.emit(IrType::I64, InstKind::SliceLen(col_val), expr.span)
                                } else {
                                    self.emit(IrType::I64, InstKind::VecLen(col_val), expr.span)
                                };
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Eq, len, zero),
                                    expr.span,
                                )
                            }
                            "as_slice" => {
                                if is_mut_slice {
                                    self.emit(ir_ty, InstKind::SliceAsImmut(col_val), expr.span)
                                } else {
                                    let zero =
                                        self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                    let len =
                                        self.emit(IrType::I64, InstKind::VecLen(col_val), expr.span);
                                    self.emit(
                                        ir_ty,
                                        InstKind::SliceFromVec {
                                            vec: col_val,
                                            start: zero,
                                            end: len,
                                        },
                                        expr.span,
                                    )
                                }
                            }
                            "as_mut_slice" => {
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                let len =
                                    self.emit(IrType::I64, InstKind::VecLen(col_val), expr.span);
                                self.emit(
                                    ir_ty,
                                    InstKind::SliceFromVec {
                                        vec: col_val,
                                        start: zero,
                                        end: len,
                                    },
                                    expr.span,
                                )
                            }
                            "slice_mut" => self.emit(
                                ir_ty,
                                InstKind::SliceFromVec {
                                    vec: col_val,
                                    start: arg_vals[0],
                                    end: arg_vals[1],
                                },
                                expr.span,
                            ),
                            "swap" => {
                                if is_slice {
                                    self.emit(
                                        IrType::Unit,
                                        InstKind::SliceSwap {
                                            slice: col_val,
                                            i: arg_vals[0],
                                            j: arg_vals[1],
                                        },
                                        expr.span,
                                    )
                                } else {
                                    self.emit(
                                        IrType::Unit,
                                        InstKind::VecSwap {
                                            vec: col_val,
                                            i: arg_vals[0],
                                            j: arg_vals[1],
                                        },
                                        expr.span,
                                    )
                                }
                            }
                            "push" => self.emit(
                                IrType::Unit,
                                InstKind::VecPush {
                                    vec: col_val,
                                    value: arg_vals[0],
                                },
                                expr.span,
                            ),
                            "pop" => self.emit(ir_ty, InstKind::VecPop(col_val), expr.span),
                            "get" => {
                                let idx_v = arg_vals[0];
                                let res_local = self.alloc_local(
                                    "__col_get".to_string(),
                                    ir_ty.clone(),
                                    true,
                                    false,
                                    expr.span,
                                );
                                let len = if is_slice {
                                    self.emit(IrType::I64, InstKind::SliceLen(col_val), expr.span)
                                } else {
                                    self.emit(IrType::I64, InstKind::VecLen(col_val), expr.span)
                                };
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                let ge0 = self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Ge, idx_v, zero),
                                    expr.span,
                                );
                                let check_upper_bb = self.new_block();
                                let in_bounds_bb = self.new_block();
                                let oob_bb = self.new_block();
                                let join_bb = self.new_block();
                                self.terminate(Terminator::Branch {
                                    cond: ge0,
                                    then_bb: check_upper_bb,
                                    else_bb: oob_bb,
                                });
                                self.switch_to(check_upper_bb);
                                let lt = self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Lt, idx_v, len),
                                    expr.span,
                                );
                                self.terminate(Terminator::Branch {
                                    cond: lt,
                                    then_bb: in_bounds_bb,
                                    else_bb: oob_bb,
                                });
                                self.switch_to(in_bounds_bb);
                                let ev = if is_slice {
                                    self.emit(
                                        elem_ir_ty,
                                        InstKind::SliceGet {
                                            slice: col_val,
                                            index: idx_v,
                                        },
                                        expr.span,
                                    )
                                } else {
                                    self.emit(
                                        elem_ir_ty,
                                        InstKind::VecGet {
                                            vec: col_val,
                                            index: idx_v,
                                        },
                                        expr.span,
                                    )
                                };
                                let some_v =
                                    self.emit(ir_ty.clone(), InstKind::MakeSome(ev), expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::LocalSet(res_local, some_v),
                                    expr.span,
                                );
                                self.terminate(Terminator::Jump(join_bb));
                                self.switch_to(oob_bb);
                                let none_v =
                                    self.emit(ir_ty.clone(), InstKind::MakeNone, expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::LocalSet(res_local, none_v),
                                    expr.span,
                                );
                                self.terminate(Terminator::Jump(join_bb));
                                self.switch_to(join_bb);
                                self.emit(ir_ty, InstKind::LocalGet(res_local), expr.span)
                            }
                            "map" => self.lower_combinator_map(
                                col_val,
                                is_slice,
                                elem_ir_ty,
                                arg_vals[0],
                                ir_ty,
                                expr.span,
                            ),
                            "filter" => self.lower_combinator_filter(
                                col_val,
                                is_slice,
                                elem_ir_ty,
                                arg_vals[0],
                                ir_ty,
                                expr.span,
                            ),
                            "fold" => self.lower_combinator_fold(
                                col_val,
                                is_slice,
                                elem_ir_ty,
                                arg_vals[0],
                                arg_vals[1],
                                ir_ty,
                                expr.span,
                            ),
                            "as_ptr" | "as_mut_ptr" => {
                                self.emit(ir_ty, InstKind::PtrOf(col_val), expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::Box(_)) => {
                        return match method.name.as_str() {
                            "as_ref" => {
                                let b_ref = self.lower_borrowed_base(receiver);
                                self.emit(ir_ty, InstKind::BoxAsRef(b_ref), expr.span)
                            }
                            "as_mut" => {
                                let b_ref = self.lower_mut_borrowed_base(receiver);
                                self.emit(ir_ty, InstKind::BoxAsRef(b_ref), expr.span)
                            }
                            "set" => {
                                let b_ref = self.lower_mut_borrowed_base(receiver);
                                let v = self.lower_expr(&args[0]);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::BoxSet {
                                        boxed: b_ref,
                                        value: v,
                                    },
                                    expr.span,
                                )
                            }
                            "into_inner" => {
                                let b_val = self.lower_expr(receiver);
                                self.emit(ir_ty, InstKind::BoxGet(b_val), expr.span)
                            }
                            "as_ptr" => {
                                let b_ref = self.lower_borrowed_base(receiver);
                                self.emit(ir_ty, InstKind::PtrOf(b_ref), expr.span)
                            }
                            "as_mut_ptr" => {
                                let b_ref = self.lower_mut_borrowed_base(receiver);
                                self.emit(ir_ty, InstKind::PtrOf(b_ref), expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::RawPtr { .. }) => {
                        let ptr_val = self.lower_expr(receiver);
                        let arg_vals: Vec<ValueId> =
                            args.iter().map(|a| self.lower_expr(a)).collect();
                        return match method.name.as_str() {
                            "is_null" => {
                                self.emit(IrType::Bool, InstKind::PtrIsNull(ptr_val), expr.span)
                            }
                            "as_const" => {
                                self.emit(ir_ty, InstKind::PtrCastConst(ptr_val), expr.span)
                            }
                            "read" => self.emit(ir_ty, InstKind::PtrRead(ptr_val), expr.span),
                            "write" => self.emit(
                                IrType::Unit,
                                InstKind::PtrWrite {
                                    ptr: ptr_val,
                                    value: arg_vals[0],
                                },
                                expr.span,
                            ),
                            "offset" | "add" => self.emit(
                                ir_ty,
                                InstKind::PtrOffset {
                                    ptr: ptr_val,
                                    delta: arg_vals[0],
                                },
                                expr.span,
                            ),
                            "sub" => {
                                let neg = self.emit(
                                    IrType::I64,
                                    InstKind::IntNeg(arg_vals[0]),
                                    expr.span,
                                );
                                self.emit(
                                    ir_ty,
                                    InstKind::PtrOffset {
                                        ptr: ptr_val,
                                        delta: neg,
                                    },
                                    expr.span,
                                )
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::Arena) => {
                        let needs_mut = matches!(
                            method.name.as_str(),
                            "reset" | "reset_zeroize" | "alloc_bytes" | "alloc_raw"
                        );
                        let arena_val = if needs_mut {
                            self.lower_mut_borrowed_base(receiver)
                        } else {
                            self.lower_borrowed_base(receiver)
                        };
                        let arg_vals: Vec<ValueId> =
                            args.iter().map(|a| self.lower_expr(a)).collect();
                        return match method.name.as_str() {
                            "capacity" => {
                                self.emit(IrType::I64, InstKind::ArenaCap(arena_val), expr.span)
                            }
                            "used" => {
                                self.emit(IrType::I64, InstKind::ArenaUsed(arena_val), expr.span)
                            }
                            "remaining" => {
                                let cap = self.emit(
                                    IrType::I64,
                                    InstKind::ArenaCap(arena_val),
                                    expr.span,
                                );
                                let used = self.emit(
                                    IrType::I64,
                                    InstKind::ArenaUsed(arena_val),
                                    expr.span,
                                );
                                self.emit(IrType::I64, InstKind::IntSub(cap, used), expr.span)
                            }
                            "reset" => self.emit(
                                IrType::Unit,
                                InstKind::ArenaReset {
                                    arena: arena_val,
                                    zeroize: false,
                                },
                                expr.span,
                            ),
                            "reset_zeroize" => self.emit(
                                IrType::Unit,
                                InstKind::ArenaReset {
                                    arena: arena_val,
                                    zeroize: true,
                                },
                                expr.span,
                            ),
                            "alloc_bytes" => self.emit(
                                ir_ty,
                                InstKind::ArenaAllocBytes {
                                    arena: arena_val,
                                    size: arg_vals[0],
                                    align: arg_vals[1],
                                },
                                expr.span,
                            ),
                            "alloc_raw" => self.emit(
                                ir_ty,
                                InstKind::ArenaAllocRaw {
                                    arena: arena_val,
                                    size: arg_vals[0],
                                    align: arg_vals[1],
                                },
                                expr.span,
                            ),
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::HashSet(elem_t)) => {
                        let needs_mut = matches!(method.name.as_str(), "insert" | "remove");
                        let set_val = if needs_mut {
                            self.lower_mut_borrowed_base(receiver)
                        } else {
                            self.lower_borrowed_base(receiver)
                        };
                        let elem_ir =
                            IrType::from_velo_type(&elem_t, self.struct_ids, self.enum_ids);
                        return match method.name.as_str() {
                            "len" => self.emit(IrType::I64, InstKind::MapLen(set_val), expr.span),
                            "is_empty" => {
                                let len =
                                    self.emit(IrType::I64, InstKind::MapLen(set_val), expr.span);
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Eq, len, zero),
                                    expr.span,
                                )
                            }
                            "contains" => {
                                let k = if elem_ir == IrType::String {
                                    self.lower_borrowed_base(&args[0])
                                } else {
                                    self.lower_expr(&args[0])
                                };
                                self.emit(
                                    IrType::Bool,
                                    InstKind::MapContainsKey {
                                        map: set_val,
                                        key: k,
                                    },
                                    expr.span,
                                )
                            }
                            "to_vec" => self.emit(ir_ty, InstKind::MapKeys(set_val), expr.span),
                            "remove" => {
                                let k = if elem_ir == IrType::String {
                                    self.lower_borrowed_base(&args[0])
                                } else {
                                    self.lower_expr(&args[0])
                                };
                                let opt = self.emit(
                                    IrType::Option(Box::new(IrType::Unit)),
                                    InstKind::MapRemove {
                                        map: set_val,
                                        key: k,
                                    },
                                    expr.span,
                                );
                                self.emit(IrType::Bool, InstKind::OptionIsSome(opt), expr.span)
                            }
                            "insert" => {
                                let k_val = self.lower_expr(&args[0]);
                                let k_loc = self.alloc_local(
                                    "__set_key".to_string(),
                                    elem_ir.clone(),
                                    false,
                                    false,
                                    args[0].span,
                                );
                                self.emit(IrType::Unit, InstKind::LocalSet(k_loc, k_val), args[0].span);
                                let k_chk = if elem_ir == IrType::String {
                                    self.emit(
                                        IrType::Ref {
                                            mutable: false,
                                            inner: Box::new(elem_ir.clone()),
                                        },
                                        InstKind::Borrow {
                                            local: k_loc,
                                            mutable: false,
                                        },
                                        args[0].span,
                                    )
                                } else {
                                    self.emit(elem_ir.clone(), InstKind::LocalGet(k_loc), args[0].span)
                                };
                                let existed = self.emit(
                                    IrType::Bool,
                                    InstKind::MapContainsKey {
                                        map: set_val,
                                        key: k_chk,
                                    },
                                    expr.span,
                                );
                                let is_new =
                                    self.emit(IrType::Bool, InstKind::BoolNot(existed), expr.span);
                                let k_ins =
                                    self.emit(elem_ir, InstKind::LocalGet(k_loc), args[0].span);
                                let unit_v =
                                    self.emit(IrType::Unit, InstKind::ConstUnit, expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::MapInsert {
                                        map: set_val,
                                        key: k_ins,
                                        value: unit_v,
                                    },
                                    expr.span,
                                );
                                is_new
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::HashMap(_, _)) => {
                        let needs_mut = matches!(method.name.as_str(), "insert" | "remove");
                        let map_val = if needs_mut {
                            self.lower_mut_borrowed_base(receiver)
                        } else {
                            self.lower_borrowed_base(receiver)
                        };
                        return match method.name.as_str() {
                            "len" => self.emit(IrType::I64, InstKind::MapLen(map_val), expr.span),
                            "is_empty" => {
                                let len =
                                    self.emit(IrType::I64, InstKind::MapLen(map_val), expr.span);
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Eq, len, zero),
                                    expr.span,
                                )
                            }
                            "insert" => {
                                let kv = self.lower_expr(&args[0]);
                                let vv = self.lower_expr(&args[1]);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::MapInsert {
                                        map: map_val,
                                        key: kv,
                                        value: vv,
                                    },
                                    expr.span,
                                )
                            }
                            "get" => {
                                let kv = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    ir_ty,
                                    InstKind::MapGet {
                                        map: map_val,
                                        key: kv,
                                    },
                                    expr.span,
                                )
                            }
                            "contains_key" => {
                                let kv = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::MapContainsKey {
                                        map: map_val,
                                        key: kv,
                                    },
                                    expr.span,
                                )
                            }
                            "remove" => {
                                let kv = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    ir_ty,
                                    InstKind::MapRemove {
                                        map: map_val,
                                        key: kv,
                                    },
                                    expr.span,
                                )
                            }
                            "keys" => self.emit(ir_ty, InstKind::MapKeys(map_val), expr.span),
                            "values" => self.emit(ir_ty, InstKind::MapValues(map_val), expr.span),
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::Error) => {
                        let ev = self.lower_expr(receiver);
                        return match method.name.as_str() {
                            "code" => self.emit(IrType::I64, InstKind::ErrorCode(ev), expr.span),
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::CancelToken) => {
                        let tv = self.lower_expr(receiver);
                        return match method.name.as_str() {
                            "is_cancelled" => self.emit(
                                IrType::Bool,
                                InstKind::CancelTokenIsCancelled(tv),
                                expr.span,
                            ),
                            "check" => {
                                let res_loc = self.alloc_local(
                                    "__tok_chk".to_string(),
                                    ir_ty.clone(),
                                    true,
                                    false,
                                    expr.span,
                                );
                                let is_c = self.emit(
                                    IrType::Bool,
                                    InstKind::CancelTokenIsCancelled(tv),
                                    expr.span,
                                );
                                let cancel_bb = self.new_block();
                                let ok_bb = self.new_block();
                                let merge_bb = self.new_block();
                                self.terminate(Terminator::Branch {
                                    cond: is_c,
                                    then_bb: cancel_bb,
                                    else_bb: ok_bb,
                                });
                                self.switch_to(cancel_bb);
                                let ce = self.emit(
                                    IrType::Error,
                                    InstKind::ConstError(AbiStatus::TaskCancelled as i32),
                                    expr.span,
                                );
                                let err_v = self.emit(ir_ty.clone(), InstKind::MakeErr(ce), expr.span);
                                self.emit(IrType::Unit, InstKind::LocalSet(res_loc, err_v), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(ok_bb);
                                let u = self.emit(IrType::Unit, InstKind::ConstUnit, expr.span);
                                let ok_v = self.emit(ir_ty.clone(), InstKind::MakeOk(u), expr.span);
                                self.emit(IrType::Unit, InstKind::LocalSet(res_loc, ok_v), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(merge_bb);
                                self.emit(ir_ty, InstKind::LocalGet(res_loc), expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::TaskGroup(ref t_velo)) => {
                        let t_velo = t_velo.as_ref().clone();
                        let g_ir_ty = IrType::from_velo_type(
                            &Type::TaskGroup(Box::new(t_velo.clone())),
                            self.struct_ids,
                            self.enum_ids,
                        );
                        let IrType::Struct(g_sid) = g_ir_ty else {
                            return self.emit(IrType::Unit, InstKind::ConstUnit, expr.span);
                        };
                        let works_ty = self.module.structs[g_sid.0 as usize].fields[2].1.clone();
                        let cleanups_ty =
                            self.module.structs[g_sid.0 as usize].fields[3].1.clone();
                        let opt_cleanup_ty = match &cleanups_ty {
                            IrType::Vec(elem) => elem.as_ref().clone(),
                            _ => IrType::Unit,
                        };
                        return match method.name.as_str() {
                            "len" => {
                                let g_ref = self.lower_borrowed_base(receiver);
                                let works = self.emit(
                                    works_ty,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                self.emit(IrType::I64, InstKind::VecLen(works), expr.span)
                            }
                            "cancel" => {
                                let g_ref = self.lower_mut_borrowed_base(receiver);
                                let tok = self.emit(
                                    IrType::CancelToken,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 1,
                                    },
                                    expr.span,
                                );
                                self.emit(IrType::Unit, InstKind::CancelTokenCancel(tok), expr.span)
                            }
                            "spawn" => {
                                let g_ref = self.lower_mut_borrowed_base(receiver);
                                let work_v = self.lower_expr(&args[0]);
                                self.emit(IrType::Unit, InstKind::TaskEffectBarrier, expr.span);
                                let works = self.emit(
                                    works_ty,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                self.emit(
                                    IrType::Unit,
                                    InstKind::VecPush {
                                        vec: works,
                                        value: work_v,
                                    },
                                    expr.span,
                                );
                                let cleanups = self.emit(
                                    cleanups_ty,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 3,
                                    },
                                    expr.span,
                                );
                                let none_c =
                                    self.emit(opt_cleanup_ty, InstKind::MakeNone, expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::VecPush {
                                        vec: cleanups,
                                        value: none_c,
                                    },
                                    expr.span,
                                )
                            }
                            "spawn_with_cleanup" => {
                                let g_ref = self.lower_mut_borrowed_base(receiver);
                                let work_v = self.lower_expr(&args[0]);
                                let cleanup_v = self.lower_expr(&args[1]);
                                self.emit(IrType::Unit, InstKind::TaskEffectBarrier, expr.span);
                                let works = self.emit(
                                    works_ty,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                self.emit(
                                    IrType::Unit,
                                    InstKind::VecPush {
                                        vec: works,
                                        value: work_v,
                                    },
                                    expr.span,
                                );
                                let cleanups = self.emit(
                                    cleanups_ty,
                                    InstKind::FieldGet {
                                        base: g_ref,
                                        field_index: 3,
                                    },
                                    expr.span,
                                );
                                let some_c = self.emit(
                                    opt_cleanup_ty,
                                    InstKind::MakeSome(cleanup_v),
                                    expr.span,
                                );
                                self.emit(
                                    IrType::Unit,
                                    InstKind::VecPush {
                                        vec: cleanups,
                                        value: some_c,
                                    },
                                    expr.span,
                                )
                            }
                            "run" => {
                                // Consumes (moves) the TaskGroup<T> -> prevents reuse (E0402)!
                                let g_val = self.lower_expr(receiver);
                                self.emit(IrType::Unit, InstKind::TaskEffectBarrier, expr.span);
                                self.lower_task_group_run(g_val, g_sid, ir_ty, expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::TaskReport(ref t_velo)) => {
                        let r_ref = self.lower_borrowed_base(receiver);
                        let ir_t = IrType::from_velo_type(t_velo, self.struct_ids, self.enum_ids);
                        let opt_err_ty = IrType::Option(Box::new(IrType::Error));
                        let vec_t_ty = IrType::Vec(Box::new(ir_t));
                        let vec_err_ty = IrType::Vec(Box::new(IrType::Error));
                        return match method.name.as_str() {
                            "is_ok" => {
                                let pe = self.emit(
                                    opt_err_ty,
                                    InstKind::FieldGet {
                                        base: r_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                let has = self.emit(IrType::Bool, InstKind::OptionIsSome(pe), expr.span);
                                self.emit(IrType::Bool, InstKind::BoolNot(has), expr.span)
                            }
                            "is_err" => {
                                let pe = self.emit(
                                    opt_err_ty,
                                    InstKind::FieldGet {
                                        base: r_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                self.emit(IrType::Bool, InstKind::OptionIsSome(pe), expr.span)
                            }
                            "primary_error" => self.emit(
                                opt_err_ty,
                                InstKind::FieldGet {
                                    base: r_ref,
                                    field_index: 2,
                                },
                                expr.span,
                            ),
                            "secondary_errors" => self.emit(
                                vec_err_ty,
                                InstKind::FieldGet {
                                    base: r_ref,
                                    field_index: 3,
                                },
                                expr.span,
                            ),
                            "completed_count" => self.emit(
                                IrType::I64,
                                InstKind::FieldGet {
                                    base: r_ref,
                                    field_index: 4,
                                },
                                expr.span,
                            ),
                            "cancelled_count" => self.emit(
                                IrType::I64,
                                InstKind::FieldGet {
                                    base: r_ref,
                                    field_index: 5,
                                },
                                expr.span,
                            ),
                            "cleanup_count" => self.emit(
                                IrType::I64,
                                InstKind::FieldGet {
                                    base: r_ref,
                                    field_index: 6,
                                },
                                expr.span,
                            ),
                            "policy_name" => {
                                let pol = self.emit(
                                    IrType::I64,
                                    InstKind::FieldGet {
                                        base: r_ref,
                                        field_index: 0,
                                    },
                                    expr.span,
                                );
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                let is_ff = self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Eq, pol, zero),
                                    expr.span,
                                );
                                let out_loc = self.alloc_local(
                                    "__pol_name".to_string(),
                                    IrType::String,
                                    true,
                                    false,
                                    expr.span,
                                );
                                let ff_bb = self.new_block();
                                let ca_bb = self.new_block();
                                let merge_bb = self.new_block();
                                self.terminate(Terminator::Branch {
                                    cond: is_ff,
                                    then_bb: ff_bb,
                                    else_bb: ca_bb,
                                });
                                self.switch_to(ff_bb);
                                let s_ff = self.module.intern_string("fail_fast".to_string());
                                let v_ff = self.emit(
                                    IrType::String,
                                    InstKind::ConstString(s_ff),
                                    expr.span,
                                );
                                self.emit(IrType::Unit, InstKind::LocalSet(out_loc, v_ff), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(ca_bb);
                                let s_ca = self.module.intern_string("collect_all".to_string());
                                let v_ca = self.emit(
                                    IrType::String,
                                    InstKind::ConstString(s_ca),
                                    expr.span,
                                );
                                self.emit(IrType::Unit, InstKind::LocalSet(out_loc, v_ca), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(merge_bb);
                                self.emit(IrType::String, InstKind::LocalGet(out_loc), expr.span)
                            }
                            "results" => {
                                let res_loc = self.alloc_local(
                                    "__rep_res".to_string(),
                                    ir_ty.clone(),
                                    true,
                                    false,
                                    expr.span,
                                );
                                let pe = self.emit(
                                    opt_err_ty,
                                    InstKind::FieldGet {
                                        base: r_ref,
                                        field_index: 2,
                                    },
                                    expr.span,
                                );
                                let has_err =
                                    self.emit(IrType::Bool, InstKind::OptionIsSome(pe), expr.span);
                                let err_bb = self.new_block();
                                let ok_bb = self.new_block();
                                let merge_bb = self.new_block();
                                self.terminate(Terminator::Branch {
                                    cond: has_err,
                                    then_bb: err_bb,
                                    else_bb: ok_bb,
                                });
                                self.switch_to(err_bb);
                                let e = self.emit(IrType::Error, InstKind::OptionUnwrap(pe), expr.span);
                                let rv = self.emit(ir_ty.clone(), InstKind::MakeErr(e), expr.span);
                                self.emit(IrType::Unit, InstKind::LocalSet(res_loc, rv), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(ok_bb);
                                let vals = self.emit(
                                    vec_t_ty,
                                    InstKind::FieldGet {
                                        base: r_ref,
                                        field_index: 1,
                                    },
                                    expr.span,
                                );
                                let ov = self.emit(ir_ty.clone(), InstKind::MakeOk(vals), expr.span);
                                self.emit(IrType::Unit, InstKind::LocalSet(res_loc, ov), expr.span);
                                self.terminate(Terminator::Jump(merge_bb));

                                self.switch_to(merge_bb);
                                self.emit(ir_ty, InstKind::LocalGet(res_loc), expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::String) => {
                        let s_ref = self.lower_borrowed_base(receiver);
                        return match method.name.as_str() {
                            "len" => self.emit(IrType::I64, InstKind::StrLen(s_ref), expr.span),
                            "is_empty" => {
                                let len =
                                    self.emit(IrType::I64, InstKind::StrLen(s_ref), expr.span);
                                let zero = self.emit(IrType::I64, InstKind::ConstInt(0), expr.span);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::IntCmp(CmpOp::Eq, len, zero),
                                    expr.span,
                                )
                            }
                            "contains" => {
                                let sub_ref = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::StrContains(s_ref, sub_ref),
                                    expr.span,
                                )
                            }
                            "starts_with" => {
                                let pre_ref = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::StrStartsWith(s_ref, pre_ref),
                                    expr.span,
                                )
                            }
                            "ends_with" => {
                                let suf_ref = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    IrType::Bool,
                                    InstKind::StrEndsWith(s_ref, suf_ref),
                                    expr.span,
                                )
                            }
                            "trim" => self.emit(IrType::String, InstKind::StrTrim(s_ref), expr.span),
                            "to_upper" => {
                                self.emit(IrType::String, InstKind::StrToUpper(s_ref), expr.span)
                            }
                            "to_lower" => {
                                self.emit(IrType::String, InstKind::StrToLower(s_ref), expr.span)
                            }
                            "split" => {
                                let sep_ref = self.lower_borrowed_base(&args[0]);
                                self.emit(
                                    ir_ty,
                                    InstKind::StrSplit {
                                        str_val: s_ref,
                                        sep: sep_ref,
                                    },
                                    expr.span,
                                )
                            }
                            "as_bytes" => {
                                self.emit(ir_ty, InstKind::StrAsBytes(s_ref), expr.span)
                            }
                            "byte_at" => {
                                let idx_v = self.lower_expr(&args[0]);
                                self.emit(
                                    ir_ty,
                                    InstKind::StrByteAt {
                                        str_val: s_ref,
                                        index: idx_v,
                                    },
                                    expr.span,
                                )
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::Int(src_it)) => {
                        let mut recv_v = self.lower_expr(receiver);
                        if let IrType::Ref { inner, .. } = self.expr_ir_type(receiver.id) {
                            recv_v = self.emit(*inner, InstKind::Deref(recv_v), receiver.span);
                        }
                        let src_ty = IrType::from_int_type(src_it);
                        let arg_vals: Vec<ValueId> =
                            args.iter().map(|a| self.lower_expr(a)).collect();
                        let mname = method.name.as_str();
                        return match mname {
                            "wrapping_add" => self.emit(
                                src_ty,
                                InstKind::IntWrapAdd(recv_v, arg_vals[0]),
                                expr.span,
                            ),
                            "wrapping_sub" => self.emit(
                                src_ty,
                                InstKind::IntWrapSub(recv_v, arg_vals[0]),
                                expr.span,
                            ),
                            "wrapping_mul" => self.emit(
                                src_ty,
                                InstKind::IntWrapMul(recv_v, arg_vals[0]),
                                expr.span,
                            ),
                            "rotate_left" => self.emit(
                                src_ty,
                                InstKind::IntRotL(recv_v, arg_vals[0]),
                                expr.span,
                            ),
                            "rotate_right" => self.emit(
                                src_ty,
                                InstKind::IntRotR(recv_v, arg_vals[0]),
                                expr.span,
                            ),
                            _ => {
                                if let Some(dst_suf) = mname.strip_prefix("wrapping_to_")
                                    && let Some(dst_it) = IntType::from_suffix_str(dst_suf)
                                {
                                    let dst_ty = IrType::from_int_type(dst_it);
                                    self.emit(
                                        dst_ty.clone(),
                                        InstKind::IntCast {
                                            src: recv_v,
                                            src_ty,
                                            dst_ty,
                                        },
                                        expr.span,
                                    )
                                } else {
                                    self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
                                }
                            }
                        };
                    }
                    Some(Type::Percentage) => {
                        let pv = self.lower_expr(receiver);
                        let arg_vals: Vec<ValueId> =
                            args.iter().map(|a| self.lower_expr(a)).collect();
                        return match method.name.as_str() {
                            "value" => pv,
                            "as_ratio" => {
                                let hundred = self.emit(
                                    IrType::Decimal,
                                    InstKind::ConstDecimal(Decimal::from_i64(100)),
                                    expr.span,
                                );
                                let r = self.emit(
                                    IrType::Result(
                                        Box::new(IrType::Decimal),
                                        Box::new(IrType::DecimalError),
                                    ),
                                    InstKind::DecDivExact(pv, hundred),
                                    expr.span,
                                );
                                self.emit(IrType::Decimal, InstKind::ResultUnwrap(r), expr.span)
                            }
                            "of" => {
                                let hundred = self.emit(
                                    IrType::Decimal,
                                    InstKind::ConstDecimal(Decimal::from_i64(100)),
                                    expr.span,
                                );
                                let r = self.emit(
                                    IrType::Result(
                                        Box::new(IrType::Decimal),
                                        Box::new(IrType::DecimalError),
                                    ),
                                    InstKind::DecDivExact(pv, hundred),
                                    expr.span,
                                );
                                let ratio = self.emit(
                                    IrType::Decimal,
                                    InstKind::ResultUnwrap(r),
                                    expr.span,
                                );
                                let raw = self.emit(
                                    IrType::Decimal,
                                    InstKind::DecMul(arg_vals[0], ratio),
                                    expr.span,
                                );
                                self.emit(
                                    ir_ty,
                                    InstKind::DecRound {
                                        val: raw,
                                        scale: arg_vals[1],
                                        mode: arg_vals[2],
                                    },
                                    expr.span,
                                )
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    Some(Type::DynamicMoney) => {
                        let dm_ref = self.lower_borrowed_base(receiver);
                        return match method.name.as_str() {
                            "currency" => self.emit(
                                IrType::String,
                                InstKind::DynamicMoneyCurrency(dm_ref),
                                expr.span,
                            ),
                            "amount" => self.emit(
                                IrType::Decimal,
                                InstKind::DynamicMoneyAmount(dm_ref),
                                expr.span,
                            ),
                            "add" | "sub" => {
                                let other_ref = self.lower_borrowed_base(&args[0]);
                                let c1 = self.emit(
                                    IrType::String,
                                    InstKind::DynamicMoneyCurrency(dm_ref),
                                    expr.span,
                                );
                                let c2 = self.emit(
                                    IrType::String,
                                    InstKind::DynamicMoneyCurrency(other_ref),
                                    expr.span,
                                );
                                let same =
                                    self.emit(IrType::Bool, InstKind::StrEq(c1, c2), expr.span);
                                let res_local = self.alloc_local(
                                    "__dm_res".to_string(),
                                    ir_ty.clone(),
                                    true,
                                    false,
                                    expr.span,
                                );
                                let ok_bb = self.new_block();
                                let err_bb = self.new_block();
                                let join_bb = self.new_block();
                                self.terminate(Terminator::Branch {
                                    cond: same,
                                    then_bb: ok_bb,
                                    else_bb: err_bb,
                                });
                                self.switch_to(ok_bb);
                                let a1 = self.emit(
                                    IrType::Decimal,
                                    InstKind::DynamicMoneyAmount(dm_ref),
                                    expr.span,
                                );
                                let a2 = self.emit(
                                    IrType::Decimal,
                                    InstKind::DynamicMoneyAmount(other_ref),
                                    expr.span,
                                );
                                let combined = if method.name == "add" {
                                    self.emit(
                                        IrType::Decimal,
                                        InstKind::DecAdd(a1, a2),
                                        expr.span,
                                    )
                                } else {
                                    self.emit(
                                        IrType::Decimal,
                                        InstKind::DecSub(a1, a2),
                                        expr.span,
                                    )
                                };
                                let dm = self.emit(
                                    IrType::DynamicMoney,
                                    InstKind::MakeDynamicMoney {
                                        currency: c1,
                                        amount: combined,
                                    },
                                    expr.span,
                                );
                                let ok_v =
                                    self.emit(ir_ty.clone(), InstKind::MakeOk(dm), expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::LocalSet(res_local, ok_v),
                                    expr.span,
                                );
                                self.terminate(Terminator::Jump(join_bb));
                                self.switch_to(err_bb);
                                let code = self.emit(
                                    IrType::DecimalError,
                                    InstKind::ConstError(AbiStatus::CurrencyMismatch as i32),
                                    expr.span,
                                );
                                let err_v =
                                    self.emit(ir_ty.clone(), InstKind::MakeErr(code), expr.span);
                                self.emit(
                                    IrType::Unit,
                                    InstKind::LocalSet(res_local, err_v),
                                    expr.span,
                                );
                                self.terminate(Terminator::Jump(join_bb));
                                self.switch_to(join_bb);
                                self.emit(ir_ty, InstKind::LocalGet(res_local), expr.span)
                            }
                            _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                        };
                    }
                    _ => {}
                }

                // Builtin methods: strictly left-to-right (receiver first, then args)
                let recv_ty = self.expr_ir_type(receiver.id);
                let recv_v = self.lower_expr(receiver);
                let arg_vals: Vec<ValueId> = args.iter().map(|a| self.lower_expr(a)).collect();
                match method.name.as_str() {
                    "discard" => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                    "is_ok" => self.emit(IrType::Bool, InstKind::ResultIsOk(recv_v), expr.span),
                    "is_err" => self.emit(IrType::Bool, InstKind::ResultIsErr(recv_v), expr.span),
                    "is_some" => self.emit(IrType::Bool, InstKind::OptionIsSome(recv_v), expr.span),
                    "is_none" => {
                        let s = self.emit(IrType::Bool, InstKind::OptionIsSome(recv_v), expr.span);
                        self.emit(IrType::Bool, InstKind::BoolNot(s), expr.span)
                    }
                    "unwrap" => {
                        if matches!(recv_ty, IrType::Option(_)) {
                            self.emit(ir_ty, InstKind::OptionUnwrap(recv_v), expr.span)
                        } else {
                            self.emit(ir_ty, InstKind::ResultUnwrap(recv_v), expr.span)
                        }
                    }
                    "unwrap_or" => {
                        let res_local = self.alloc_local(
                            "__opt_or".to_string(),
                            ir_ty.clone(),
                            true,
                            false,
                            expr.span,
                        );
                        let is_s =
                            self.emit(IrType::Bool, InstKind::OptionIsSome(recv_v), expr.span);
                        let some_bb = self.new_block();
                        let none_bb = self.new_block();
                        let join_bb = self.new_block();
                        self.terminate(Terminator::Branch {
                            cond: is_s,
                            then_bb: some_bb,
                            else_bb: none_bb,
                        });
                        self.switch_to(some_bb);
                        let u = self.emit(ir_ty.clone(), InstKind::OptionUnwrap(recv_v), expr.span);
                        self.emit(IrType::Unit, InstKind::LocalSet(res_local, u), expr.span);
                        self.terminate(Terminator::Jump(join_bb));
                        self.switch_to(none_bb);
                        self.emit(
                            IrType::Unit,
                            InstKind::LocalSet(res_local, arg_vals[0]),
                            expr.span,
                        );
                        self.terminate(Terminator::Jump(join_bb));
                        self.switch_to(join_bb);
                        self.emit(ir_ty, InstKind::LocalGet(res_local), expr.span)
                    }
                    "div_exact" => self.emit(
                        ir_ty,
                        InstKind::DecDivExact(recv_v, arg_vals[0]),
                        expr.span,
                    ),
                    "div_round" => self.emit(
                        ir_ty,
                        InstKind::DecDivRound {
                            lhs: recv_v,
                            rhs: arg_vals[0],
                            scale: arg_vals[1],
                            mode: arg_vals[2],
                        },
                        expr.span,
                    ),
                    "round" => self.emit(
                        ir_ty,
                        InstKind::DecRound {
                            val: recv_v,
                            scale: arg_vals[0],
                            mode: arg_vals[1],
                        },
                        expr.span,
                    ),
                    "amount" => self.emit(IrType::Decimal, InstKind::MoneyAmount(recv_v), expr.span),
                    "convert" => self.emit(
                        ir_ty,
                        InstKind::MoneyConvert {
                            money: recv_v,
                            rate: arg_vals[0],
                            scale: arg_vals[1],
                            mode: arg_vals[2],
                        },
                        expr.span,
                    ),
                    _ => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                }
            }
            ast::ExprKind::Cast { expr: inner, .. } => {
                let v = self.lower_expr(inner);
                let src_ty = self.expr_ir_type(inner.id);
                if src_ty == IrType::I64 && ir_ty == IrType::Decimal {
                    self.emit(IrType::Decimal, InstKind::DecFromI64(v), expr.span)
                } else {
                    v
                }
            }
            ast::ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let res_local = self.alloc_local("__if_res".to_string(), ir_ty.clone(), true, false, expr.span);
                let c = self.lower_expr(cond);
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let join_bb = self.new_block();
                self.terminate(Terminator::Branch {
                    cond: c,
                    then_bb,
                    else_bb,
                });

                self.switch_to(then_bb);
                let tv = self.lower_block(then_branch);
                if !self.is_current_terminated() {
                    if ir_ty != IrType::Unit {
                        self.emit(IrType::Unit, InstKind::LocalSet(res_local, tv), then_branch.span);
                    }
                    self.terminate(Terminator::Jump(join_bb));
                }

                self.switch_to(else_bb);
                if let Some(eb) = else_branch {
                    let ev = self.lower_expr(eb);
                    if !self.is_current_terminated() {
                        if ir_ty != IrType::Unit {
                            self.emit(IrType::Unit, InstKind::LocalSet(res_local, ev), eb.span);
                        }
                        self.terminate(Terminator::Jump(join_bb));
                    }
                } else {
                    self.terminate(Terminator::Jump(join_bb));
                }

                self.switch_to(join_bb);
                if ir_ty == IrType::Unit {
                    self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
                } else {
                    self.emit(ir_ty, InstKind::LocalGet(res_local), expr.span)
                }
            }
            ast::ExprKind::Match { scrutinee, arms } => {
                self.lower_match(scrutinee, arms, ir_ty, expr.span)
            }
            ast::ExprKind::Block(b) => self.lower_block(b),
            ast::ExprKind::UnsafeBlock(b) => {
                self.emit(IrType::Unit, InstKind::UnsafeEffectBarrier, expr.span);
                self.lower_block(b)
            }
            ast::ExprKind::StructLiteral { name, fields, .. } => {
                let sname = self
                    .checked
                    .resolved_structs
                    .get(&expr.id)
                    .map(String::as_str)
                    .unwrap_or(&name.name);
                let sid = self.struct_ids[sname];
                // Evaluate field initializers STRICTLY left-to-right in source order!
                let mut evaluated: HashMap<&str, ValueId> = HashMap::with_capacity(fields.len());
                for f in fields {
                    let v = self.lower_expr(&f.value);
                    evaluated.insert(f.name.name.as_str(), v);
                }
                // Pack into canonical declaration field order
                let field_order: Vec<String> = self.module.structs[sid.0 as usize]
                    .fields
                    .iter()
                    .map(|(n, _)| n.clone())
                    .collect();
                let ordered_vals: Vec<ValueId> = field_order
                    .iter()
                    .map(|fname| {
                        evaluated.get(fname.as_str()).copied().unwrap_or_else(|| {
                            self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
                        })
                    })
                    .collect();
                self.emit(
                    IrType::Struct(sid),
                    InstKind::StructNew {
                        struct_id: sid,
                        fields: ordered_vals,
                    },
                    expr.span,
                )
            }
            ast::ExprKind::Tuple(elems) => {
                let vals: Vec<ValueId> = elems.iter().map(|e| self.lower_expr(e)).collect();
                self.emit(ir_ty, InstKind::TupleNew(vals), expr.span)
            }
            ast::ExprKind::ArrayLiteral(elems) => {
                let vals: Vec<ValueId> = elems.iter().map(|e| self.lower_expr(e)).collect();
                self.emit(ir_ty, InstKind::VecNew(vals), expr.span)
            }
            ast::ExprKind::Index { receiver, index } => {
                let recv_ty = self.expr_ir_type(receiver.id);
                let deref_recv = match &recv_ty {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if matches!(deref_recv, IrType::Slice(_)) {
                    let slice_v = self.lower_expr(receiver);
                    let idx_v = self.lower_expr(index);
                    self.emit(
                        ir_ty,
                        InstKind::SliceGet {
                            slice: slice_v,
                            index: idx_v,
                        },
                        expr.span,
                    )
                } else if matches!(deref_recv, IrType::MutSlice(_)) {
                    let slice_ref = self.lower_borrowed_base(receiver);
                    let idx_v = self.lower_expr(index);
                    self.emit(
                        ir_ty,
                        InstKind::SliceGet {
                            slice: slice_ref,
                            index: idx_v,
                        },
                        expr.span,
                    )
                } else {
                    let vec_ref = self.lower_borrowed_base(receiver);
                    let idx_v = self.lower_expr(index);
                    self.emit(
                        ir_ty,
                        InstKind::VecGet {
                            vec: vec_ref,
                            index: idx_v,
                        },
                        expr.span,
                    )
                }
            }
            ast::ExprKind::Slice {
                receiver,
                start,
                end,
            } => {
                let recv_ty = self.expr_ir_type(receiver.id);
                let deref_recv = match &recv_ty {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if matches!(deref_recv, IrType::Slice(_)) {
                    let slice_v = self.lower_expr(receiver);
                    let st_v = self.lower_expr(start);
                    let en_v = self.lower_expr(end);
                    self.emit(
                        ir_ty,
                        InstKind::SliceSub {
                            slice: slice_v,
                            start: st_v,
                            end: en_v,
                        },
                        expr.span,
                    )
                } else if matches!(deref_recv, IrType::MutSlice(_)) {
                    let slice_ref = self.lower_mut_borrowed_base(receiver);
                    let st_v = self.lower_expr(start);
                    let en_v = self.lower_expr(end);
                    self.emit(
                        ir_ty,
                        InstKind::SliceSub {
                            slice: slice_ref,
                            start: st_v,
                            end: en_v,
                        },
                        expr.span,
                    )
                } else {
                    let vec_ref = self.lower_borrowed_base(receiver);
                    let st_v = self.lower_expr(start);
                    let en_v = self.lower_expr(end);
                    self.emit(
                        ir_ty,
                        InstKind::SliceFromVec {
                            vec: vec_ref,
                            start: st_v,
                            end: en_v,
                        },
                        expr.span,
                    )
                }
            }
            ast::ExprKind::Closure { params, body, .. } => {
                self.lower_closure(expr.id, params, body, ir_ty, expr.span)
            }
            ast::ExprKind::Field { receiver, field } => {
                let recv_ty = self.expr_ir_type(receiver.id);
                let field_index = self.resolve_field_index(&recv_ty, &field.name);
                let base = self.lower_borrowed_base(receiver);
                self.emit(
                    ir_ty,
                    InstKind::FieldGet { base, field_index },
                    expr.span,
                )
            }
            ast::ExprKind::TupleIndex {
                receiver, index, ..
            } => {
                let base = self.lower_borrowed_base(receiver);
                self.emit(
                    ir_ty,
                    InstKind::FieldGet {
                        base,
                        field_index: *index as u32,
                    },
                    expr.span,
                )
            }
            ast::ExprKind::Try(inner) => {
                // Real CFG early-return propagation for `?` on Result<T, E>
                let res_v = self.lower_expr(inner);
                let err_ty = match self.expr_ir_type(inner.id) {
                    IrType::Result(_, e) => *e,
                    _ => IrType::Error,
                };
                let is_ok = self.emit(IrType::Bool, InstKind::ResultIsOk(res_v), expr.span);
                let ok_bb = self.new_block();
                let err_bb = self.new_block();
                self.terminate(Terminator::Branch {
                    cond: is_ok,
                    then_bb: ok_bb,
                    else_bb: err_bb,
                });

                self.switch_to(err_bb);
                let err_val = self.emit(err_ty, InstKind::ResultUnwrapErr(res_v), expr.span);
                let ret_ty = self.fn_return_ty.clone();
                let ret_err = self.emit(ret_ty, InstKind::MakeErr(err_val), expr.span);
                self.terminate(Terminator::Return(ret_err));

                self.switch_to(ok_bb);
                self.emit(ir_ty, InstKind::ResultUnwrap(res_v), expr.span)
            }
        }
    }

    /// Synthesizes (or retrieves cached) closure-compatible thunk for a named top-level function.
    fn get_or_create_fn_thunk(&mut self, target: FuncId, fn_ir_ty: &IrType, span: Span) -> FuncId {
        if let Some(&existing) = self.fn_thunks.get(&target) {
            return existing;
        }
        let (param_tys, ret_ty) = match fn_ir_ty {
            IrType::Fn {
                params,
                return_type,
            } => (params.clone(), return_type.as_ref().clone()),
            _ => (Vec::new(), IrType::Unit),
        };
        let thunk_id = FuncId(self.module.functions.len() as u32);
        let target_name = self.module.functions[target.0 as usize].name.clone();
        let mut params = Vec::with_capacity(1 + param_tys.len());
        params.push(("__env".to_string(), IrType::OpaquePtr));
        let mut instructions = Vec::new();
        let mut call_args = Vec::with_capacity(param_tys.len());
        let mut next_val = 0u32;
        for (i, pty) in param_tys.into_iter().enumerate() {
            params.push((format!("p{i}"), pty.clone()));
            let vid = ValueId(next_val);
            next_val += 1;
            instructions.push(Instruction {
                result: vid,
                ty: pty,
                kind: InstKind::ParamGet((i + 1) as u32),
                span,
            });
            call_args.push(vid);
        }
        let res_vid = ValueId(next_val);
        instructions.push(Instruction {
            result: res_vid,
            ty: ret_ty.clone(),
            kind: InstKind::Call {
                callee: target,
                args: call_args,
            },
            span,
        });
        self.module.functions.push(IrFunction {
            id: thunk_id,
            is_pub: false,
            extern_abi: None,
            link_name: None,
            name: format!("__thunk_{}_{}", target_name.replace("::", "__"), thunk_id.0),
            params,
            return_type: ret_ty,
            effects: Vec::new(),
            locals: Vec::new(),
            blocks: vec![BasicBlock {
                id: BlockId(0),
                instructions,
                terminator: Some(Terminator::Return(res_vid)),
            }],
        });
        self.fn_thunks.insert(target, thunk_id);
        thunk_id
    }

    /// Lowers a closure expression into a persistent capture env (if capturing) and a synthesized `IrFunction`.
    fn lower_closure(
        &mut self,
        closure_id: ast::NodeId,
        params: &[ast::ClosureParam],
        body: &ast::Expr,
        fn_ir_ty: IrType,
        span: Span,
    ) -> ValueId {
        let captures = self
            .resolution
            .closure_captures
            .get(&closure_id)
            .cloned()
            .unwrap_or_default();

        // Capture outer variables by value in enclosing scope (checked by velo-ownership!)
        let mut cap_vals = Vec::with_capacity(captures.len());
        let mut cap_fields = Vec::with_capacity(captures.len());
        for &cap_sym in &captures {
            if let Some(&outer_lid) = self.sym_to_local.get(&cap_sym) {
                let cty = self.locals[outer_lid.0 as usize].ty.clone();
                let cv = self.emit(cty.clone(), InstKind::LocalGet(outer_lid), span);
                cap_vals.push(cv);
                cap_fields.push((self.resolution.symbol(cap_sym).name.clone(), cty));
            }
        }

        let (env_sid, env_val) = if !cap_vals.is_empty() {
            let sid = StructId(self.module.structs.len() as u32);
            self.module.structs.push(IrStructDef {
                id: sid,
                name: format!("__ClosureEnv_{}", sid.0),
                fields: cap_fields.clone(),
                is_repr_c: false,
            });
            let ev = self.emit(
                IrType::OpaquePtr,
                InstKind::ClosureEnvNew {
                    struct_id: sid,
                    fields: cap_vals,
                },
                span,
            );
            (Some(sid), Some(ev))
        } else {
            (None, None)
        };

        let (param_tys, ret_ty) = match &fn_ir_ty {
            IrType::Fn {
                params: pt,
                return_type: rt,
            } => (pt.clone(), rt.as_ref().clone()),
            _ => (Vec::new(), IrType::Unit),
        };

        // Reserve slot in module.functions so nested closures inside `body` append cleanly after us
        let closure_fid = FuncId(self.module.functions.len() as u32);
        let closure_name = format!("__closure_{}", closure_fid.0);
        self.module.functions.push(IrFunction {
            id: closure_fid,
            is_pub: false,
            extern_abi: None,
            link_name: None,
            name: closure_name.clone(),
            params: Vec::new(),
            return_type: ret_ty.clone(),
            effects: Vec::new(),
            locals: Vec::new(),
            blocks: Vec::new(),
        });

        let mut inner = FnLowerer {
            module: self.module,
            resolution: self.resolution,
            checked: self.checked,
            struct_ids: self.struct_ids,
            enum_ids: self.enum_ids,
            fn_ids: self.fn_ids,
            extern_fn_ids: self.extern_fn_ids,
            const_exprs: self.const_exprs,
            fn_thunks: self.fn_thunks,
            fn_return_ty: ret_ty.clone(),
            locals: Vec::new(),
            sym_to_local: HashMap::new(),
            blocks: Vec::new(),
            current_bb: BlockId(0),
            next_val: 0,
            loop_stack: Vec::new(),
        };
        inner.new_block(); // bb0

        // Param 0: opaque environment pointer; unpack captured locals first
        let mut ir_params = Vec::with_capacity(1 + params.len());
        ir_params.push(("__env".to_string(), IrType::OpaquePtr));
        if let Some(sid) = env_sid {
            let env_p = inner.emit(IrType::OpaquePtr, InstKind::ParamGet(0), span);
            for (i, (&cap_sym, (cname, cty))) in captures.iter().zip(cap_fields.iter()).enumerate() {
                let cap_lid = inner.alloc_local(cname.clone(), cty.clone(), false, false, span);
                inner.sym_to_local.insert(cap_sym, cap_lid);
                let fv = inner.emit(
                    cty.clone(),
                    InstKind::ClosureEnvGet {
                        env: env_p,
                        struct_id: sid,
                        field_index: i as u32,
                    },
                    span,
                );
                inner.emit(IrType::Unit, InstKind::LocalSet(cap_lid, fv), span);
            }
        }

        // Params 1..=N: explicit closure parameters
        for (i, (p, pty)) in params.iter().zip(param_tys.iter()).enumerate() {
            ir_params.push((p.name.name.clone(), pty.clone()));
            let lid = inner.alloc_local(p.name.name.clone(), pty.clone(), false, true, p.span);
            if let Some(&psym) = self.resolution.node_symbols.get(&p.id) {
                inner.sym_to_local.insert(psym, lid);
            }
            let pv = inner.emit(pty.clone(), InstKind::ParamGet((i + 1) as u32), p.span);
            inner.emit(IrType::Unit, InstKind::LocalSet(lid, pv), p.span);
        }

        let body_val = inner.lower_expr(body);
        if !inner.is_current_terminated() {
            let rv = if ret_ty == IrType::Unit {
                inner.emit(IrType::Unit, InstKind::ConstUnit, body.span)
            } else {
                body_val
            };
            inner.terminate(Terminator::Return(rv));
        }

        let locals = inner.locals;
        let blocks = inner.blocks;
        self.module.functions[closure_fid.0 as usize] = IrFunction {
            id: closure_fid,
            is_pub: false,
            extern_abi: None,
            link_name: None,
            name: closure_name,
            params: ir_params,
            return_type: ret_ty,
            effects: Vec::new(),
            locals,
            blocks,
        };

        self.emit(
            fn_ir_ty,
            InstKind::MakeClosure {
                func: closure_fid,
                env: env_val,
            },
            span,
        )
    }

    /// `x.clone()`: a value that shares no changeable memory with `x` (VELO-SPEC-047).
    fn lower_clone_call(&mut self, receiver: &ast::Expr, span: Span) -> ValueId {
        let ty = match self.expr_ir_type(receiver.id) {
            IrType::Ref { inner, .. } => *inner,
            other => other,
        };
        let by_ref = matches!(self.expr_ir_type(receiver.id), IrType::Ref { .. });
        let mut v = self.lower_borrowed_base(receiver);
        if !by_ref && self.resolve_place_expr(receiver).is_none() {
            v = self.borrow_temporary(v, &ty, span);
        }
        self.clone_from_ref(v, &ty, span)
    }

    fn borrow_temporary(&mut self, v: ValueId, ty: &IrType, span: Span) -> ValueId {
        let tmp = self.alloc_local("__clone_src".to_string(), ty.clone(), false, false, span);
        self.emit(IrType::Unit, InstKind::LocalSet(tmp, v), span);
        let ref_ty = IrType::Ref { mutable: false, inner: Box::new(ty.clone()) };
        self.emit(ref_ty, InstKind::Borrow { local: tmp, mutable: false }, span)
    }

    fn clone_from_ref(&mut self, v: ValueId, ty: &IrType, span: Span) -> ValueId {
        if !self.module.holds_collection(ty) {
            return self.emit(ty.clone(), InstKind::Deref(v), span);
        }
        let callee = self.clone_function(ty, span);
        self.emit(ty.clone(), InstKind::Call { callee, args: vec![v] }, span)
    }

    fn clone_value(&mut self, v: ValueId, ty: &IrType, span: Span) -> ValueId {
        if !self.module.holds_collection(ty) {
            return v;
        }
        let r = self.borrow_temporary(v, ty, span);
        self.clone_from_ref(r, ty, span)
    }

    /// The function `&T -> T` that clones a `T`, created on first use. It is registered before its
    /// body is built, so recursive types work.
    fn clone_function(&mut self, ty: &IrType, span: Span) -> FuncId {
        let ref_ty = IrType::Ref { mutable: false, inner: Box::new(ty.clone()) };
        let params = vec![("x".to_string(), ref_ty.clone())];
        if let Some(f) = self.module.functions.iter().find(|f| {
            f.name.starts_with("__clone_") && f.return_type == *ty && f.params == params
        }) {
            return f.id;
        }
        let id = FuncId(self.module.functions.len() as u32);
        self.module.functions.push(IrFunction {
            id,
            is_pub: false,
            extern_abi: None,
            link_name: None,
            name: format!("__clone_{}", id.0),
            params,
            return_type: ty.clone(),
            effects: Vec::new(),
            locals: Vec::new(),
            blocks: Vec::new(),
        });
        let mut inner = FnLowerer {
            module: self.module,
            resolution: self.resolution,
            checked: self.checked,
            struct_ids: self.struct_ids,
            enum_ids: self.enum_ids,
            fn_ids: self.fn_ids,
            extern_fn_ids: self.extern_fn_ids,
            const_exprs: self.const_exprs,
            fn_thunks: self.fn_thunks,
            fn_return_ty: ty.clone(),
            locals: Vec::new(),
            sym_to_local: HashMap::new(),
            blocks: Vec::new(),
            current_bb: BlockId(0),
            next_val: 0,
            loop_stack: Vec::new(),
        };
        inner.new_block();
        let src = inner.emit(ref_ty, InstKind::ParamGet(0), span);
        let out = inner.clone_body(src, ty, span);
        inner.terminate(Terminator::Return(out));
        let (locals, blocks) = (inner.locals, inner.blocks);
        let f = &mut self.module.functions[id.0 as usize];
        f.locals = locals;
        f.blocks = blocks;
        id
    }

    fn clone_body(&mut self, src: ValueId, ty: &IrType, span: Span) -> ValueId {
        match ty {
            IrType::Vec(elem) => {
                let out = self.emit(ty.clone(), InstKind::VecCopy(src), span);
                if self.module.holds_collection(elem) {
                    let len = self.emit(IrType::I64, InstKind::VecLen(src), span);
                    self.clone_loop(len, span, |s, i| {
                        let get = InstKind::VecGet { vec: src, index: i };
                        let e = s.emit(elem.as_ref().clone(), get, span);
                        let value = s.clone_value(e, elem, span);
                        let set = InstKind::VecSet { vec: out, index: i, value };
                        s.emit(IrType::Unit, set, span);
                    });
                }
                out
            }
            IrType::HashMap(key, value) => {
                let out = self.emit(ty.clone(), InstKind::MapNew, span);
                let keys_ty = IrType::Vec(key.clone());
                let keys = self.emit(keys_ty, InstKind::MapKeys(src), span);
                let len = self.emit(IrType::I64, InstKind::VecLen(keys), span);
                self.clone_loop(len, span, |s, i| {
                    let get = InstKind::VecGet { vec: keys, index: i };
                    let k = s.emit(key.as_ref().clone(), get, span);
                    let found = s.emit(
                        IrType::Option(value.clone()),
                        InstKind::MapGet { map: src, key: k },
                        span,
                    );
                    let v = s.emit(value.as_ref().clone(), InstKind::OptionUnwrap(found), span);
                    let value = s.clone_value(v, value, span);
                    let insert = InstKind::MapInsert { map: out, key: k, value };
                    s.emit(IrType::Unit, insert, span);
                });
                out
            }
            IrType::Box(inner) => {
                let v = self.emit(inner.as_ref().clone(), InstKind::BoxGet(src), span);
                let v = self.clone_value(v, inner, span);
                self.emit(ty.clone(), InstKind::BoxNew(v), span)
            }
            IrType::Struct(_) | IrType::Tuple(_) => {
                let tys: Vec<IrType> = match ty {
                    IrType::Struct(id) => {
                        let def = &self.module.structs[id.0 as usize];
                        def.fields.iter().map(|(_, t)| t.clone()).collect()
                    }
                    IrType::Tuple(ts) => ts.clone(),
                    _ => unreachable!("struct or tuple"),
                };
                let mut fields = Vec::with_capacity(tys.len());
                for (k, t) in tys.iter().enumerate() {
                    let get = InstKind::FieldGet { base: src, field_index: k as u32 };
                    let v = self.emit(t.clone(), get, span);
                    fields.push(self.clone_value(v, t, span));
                }
                let kind = match ty {
                    IrType::Struct(id) => InstKind::StructNew { struct_id: *id, fields },
                    _ => InstKind::TupleNew(fields),
                };
                self.emit(ty.clone(), kind, span)
            }
            IrType::Option(inner) => {
                let v = self.emit(ty.clone(), InstKind::Deref(src), span);
                let some = self.emit(IrType::Bool, InstKind::OptionIsSome(v), span);
                self.clone_cases(
                    ty,
                    vec![some],
                    span,
                    |s, k| {
                        if k == 1 {
                            return s.emit(ty.clone(), InstKind::MakeNone, span);
                        }
                        let p = s.emit(inner.as_ref().clone(), InstKind::OptionUnwrap(v), span);
                        let p = s.clone_value(p, inner, span);
                        s.emit(ty.clone(), InstKind::MakeSome(p), span)
                    },
                )
            }
            IrType::Result(ok, err) => {
                let v = self.emit(ty.clone(), InstKind::Deref(src), span);
                let is_ok = self.emit(IrType::Bool, InstKind::ResultIsOk(v), span);
                self.clone_cases(ty, vec![is_ok], span, |s, k| {
                    if k == 1 {
                        let p = s.emit(err.as_ref().clone(), InstKind::ResultUnwrapErr(v), span);
                        let p = s.clone_value(p, err, span);
                        return s.emit(ty.clone(), InstKind::MakeErr(p), span);
                    }
                    let p = s.emit(ok.as_ref().clone(), InstKind::ResultUnwrap(v), span);
                    let p = s.clone_value(p, ok, span);
                    s.emit(ty.clone(), InstKind::MakeOk(p), span)
                })
            }
            IrType::Enum(id) => {
                let v = self.emit(ty.clone(), InstKind::Deref(src), span);
                let variants: Vec<Vec<IrType>> = {
                    let def = &self.module.enums[id.0 as usize];
                    def.variants.iter().map(|v| v.fields.clone()).collect()
                };
                let tag = self.emit(IrType::I64, InstKind::EnumTag(v), span);
                let mut tests = Vec::new();
                for k in 0..variants.len().saturating_sub(1) {
                    let n = self.emit(IrType::I64, InstKind::ConstInt(k as i64), span);
                    let is = InstKind::IntCmp(CmpOp::Eq, tag, n);
                    tests.push(self.emit(IrType::Bool, is, span));
                }
                self.clone_cases(ty, tests, span, |s, k| {
                    let mut fields = Vec::new();
                    for (n, t) in variants[k].iter().enumerate() {
                        let get = InstKind::EnumField {
                            base: v,
                            variant: k as u32,
                            field_index: n as u32,
                        };
                        let p = s.emit(t.clone(), get, span);
                        fields.push(s.clone_value(p, t, span));
                    }
                    let new = InstKind::EnumNew { enum_id: *id, variant: k as u32, fields };
                    s.emit(ty.clone(), new, span)
                })
            }
            _ => self.emit(ty.clone(), InstKind::Deref(src), span),
        }
    }

    /// Runs `body(self, i)` for `i` in `0..len`.
    fn clone_loop(&mut self, len: ValueId, span: Span, body: impl FnOnce(&mut Self, ValueId)) {
        let at = self.alloc_local("__clone_i".to_string(), IrType::I64, true, false, span);
        let zero = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(at, zero), span);
        let (header_bb, body_bb, exit_bb) = (self.new_block(), self.new_block(), self.new_block());
        self.terminate(Terminator::Jump(header_bb));
        self.switch_to(header_bb);
        let i = self.emit(IrType::I64, InstKind::LocalGet(at), span);
        let cond = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, i, len), span);
        self.terminate(Terminator::Branch { cond, then_bb: body_bb, else_bb: exit_bb });
        self.switch_to(body_bb);
        body(self, i);
        let one = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let next = self.emit(IrType::I64, InstKind::IntAdd(i, one), span);
        self.emit(IrType::Unit, InstKind::LocalSet(at, next), span);
        self.terminate(Terminator::Jump(header_bb));
        self.switch_to(exit_bb);
    }

    /// `build(self, k)` for the first true `tests[k]`, or for `tests.len()` when none is.
    fn clone_cases(
        &mut self,
        ty: &IrType,
        tests: Vec<ValueId>,
        span: Span,
        build: impl Fn(&mut Self, usize) -> ValueId,
    ) -> ValueId {
        let out = self.alloc_local("__clone_out".to_string(), ty.clone(), true, false, span);
        let join_bb = self.new_block();
        for k in 0..=tests.len() {
            let next_bb = tests.get(k).map(|cond| {
                let (then_bb, else_bb) = (self.new_block(), self.new_block());
                self.terminate(Terminator::Branch { cond: *cond, then_bb, else_bb });
                self.switch_to(then_bb);
                else_bb
            });
            let v = build(self, k);
            self.emit(IrType::Unit, InstKind::LocalSet(out, v), span);
            self.terminate(Terminator::Jump(join_bb));
            if let Some(bb) = next_bb {
                self.switch_to(bb);
            }
        }
        self.switch_to(join_bb);
        self.emit(ty.clone(), InstKind::LocalGet(out), span)
    }

    fn lower_combinator_map(
        &mut self,
        col_val: ValueId,
        is_slice: bool,
        elem_ty: IrType,
        fn_val: ValueId,
        out_vec_ty: IrType,
        span: Span,
    ) -> ValueId {
        let out_elem_ty = match &out_vec_ty {
            IrType::Vec(e) => e.as_ref().clone(),
            _ => IrType::Unit,
        };
        let out_v = self.emit(out_vec_ty.clone(), InstKind::VecNew(Vec::new()), span);
        let out_local = self.alloc_local("__map_out".to_string(), out_vec_ty.clone(), true, false, span);
        self.emit(IrType::Unit, InstKind::LocalSet(out_local, out_v), span);

        let len_v = if is_slice {
            self.emit(IrType::I64, InstKind::SliceLen(col_val), span)
        } else {
            self.emit(IrType::I64, InstKind::VecLen(col_val), span)
        };
        let idx_local = self.alloc_local("__map_i".to_string(), IrType::I64, true, false, span);
        let len_local = self.alloc_local("__map_len".to_string(), IrType::I64, false, false, span);
        let zero = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(len_local, len_v), span);
        let start = InstKind::BatchStart { calls: fn_val, arg: col_val, len: len_v };
        let batch = self.emit(IrType::I64, start, span);

        let header_bb = self.new_block();
        let body_bb = self.new_block();
        let exit_bb = self.new_block();
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(header_bb);
        let cur_i = self.emit(IrType::I64, InstKind::LocalGet(idx_local), span);
        let lim = self.emit(IrType::I64, InstKind::LocalGet(len_local), span);
        let cond = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, cur_i, lim), span);
        self.terminate(Terminator::Branch {
            cond,
            then_bb: body_bb,
            else_bb: exit_bb,
        });

        self.switch_to(body_bb);
        let elem = if is_slice {
            self.emit(
                elem_ty,
                InstKind::SliceGet {
                    slice: col_val,
                    index: cur_i,
                },
                span,
            )
        } else {
            self.emit(
                elem_ty,
                InstKind::VecGet {
                    vec: col_val,
                    index: cur_i,
                },
                span,
            )
        };
        self.emit(IrType::Unit, InstKind::BatchNext { batch, index: cur_i }, span);
        let mapped = self.emit(
            out_elem_ty,
            InstKind::CallIndirect {
                callee: fn_val,
                args: vec![elem],
            },
            span,
        );
        let out_ref = self.emit(
            IrType::Ref {
                mutable: true,
                inner: Box::new(out_vec_ty.clone()),
            },
            InstKind::Borrow {
                local: out_local,
                mutable: true,
            },
            span,
        );
        self.emit(
            IrType::Unit,
            InstKind::VecPush {
                vec: out_ref,
                value: mapped,
            },
            span,
        );
        let one = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let next_i = self.emit(IrType::I64, InstKind::IntAdd(cur_i, one), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, next_i), span);
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(exit_bb);
        self.emit(IrType::Unit, InstKind::BatchEnd(batch), span);
        self.emit(out_vec_ty, InstKind::LocalGet(out_local), span)
    }

    fn lower_combinator_filter(
        &mut self,
        col_val: ValueId,
        is_slice: bool,
        elem_ty: IrType,
        pred_val: ValueId,
        out_vec_ty: IrType,
        span: Span,
    ) -> ValueId {
        let out_v = self.emit(out_vec_ty.clone(), InstKind::VecNew(Vec::new()), span);
        let out_local =
            self.alloc_local("__flt_out".to_string(), out_vec_ty.clone(), true, false, span);
        self.emit(IrType::Unit, InstKind::LocalSet(out_local, out_v), span);

        let len_v = if is_slice {
            self.emit(IrType::I64, InstKind::SliceLen(col_val), span)
        } else {
            self.emit(IrType::I64, InstKind::VecLen(col_val), span)
        };
        let idx_local = self.alloc_local("__flt_i".to_string(), IrType::I64, true, false, span);
        let len_local = self.alloc_local("__flt_len".to_string(), IrType::I64, false, false, span);
        let zero = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(len_local, len_v), span);
        let start = InstKind::BatchStart { calls: pred_val, arg: col_val, len: len_v };
        let batch = self.emit(IrType::I64, start, span);

        let header_bb = self.new_block();
        let body_bb = self.new_block();
        let push_bb = self.new_block();
        let step_bb = self.new_block();
        let exit_bb = self.new_block();
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(header_bb);
        let cur_i = self.emit(IrType::I64, InstKind::LocalGet(idx_local), span);
        let lim = self.emit(IrType::I64, InstKind::LocalGet(len_local), span);
        let cond = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, cur_i, lim), span);
        self.terminate(Terminator::Branch {
            cond,
            then_bb: body_bb,
            else_bb: exit_bb,
        });

        self.switch_to(body_bb);
        let elem = if is_slice {
            self.emit(
                elem_ty.clone(),
                InstKind::SliceGet {
                    slice: col_val,
                    index: cur_i,
                },
                span,
            )
        } else {
            self.emit(
                elem_ty.clone(),
                InstKind::VecGet {
                    vec: col_val,
                    index: cur_i,
                },
                span,
            )
        };
        self.emit(IrType::Unit, InstKind::BatchNext { batch, index: cur_i }, span);
        let keep = self.emit(
            IrType::Bool,
            InstKind::CallIndirect {
                callee: pred_val,
                args: vec![elem],
            },
            span,
        );
        self.terminate(Terminator::Branch {
            cond: keep,
            then_bb: push_bb,
            else_bb: step_bb,
        });

        self.switch_to(push_bb);
        let elem2 = if is_slice {
            self.emit(
                elem_ty,
                InstKind::SliceGet {
                    slice: col_val,
                    index: cur_i,
                },
                span,
            )
        } else {
            self.emit(
                elem_ty,
                InstKind::VecGet {
                    vec: col_val,
                    index: cur_i,
                },
                span,
            )
        };
        let out_ref = self.emit(
            IrType::Ref {
                mutable: true,
                inner: Box::new(out_vec_ty.clone()),
            },
            InstKind::Borrow {
                local: out_local,
                mutable: true,
            },
            span,
        );
        self.emit(
            IrType::Unit,
            InstKind::VecPush {
                vec: out_ref,
                value: elem2,
            },
            span,
        );
        self.terminate(Terminator::Jump(step_bb));

        self.switch_to(step_bb);
        let one = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let next_i = self.emit(IrType::I64, InstKind::IntAdd(cur_i, one), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, next_i), span);
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(exit_bb);
        self.emit(IrType::Unit, InstKind::BatchEnd(batch), span);
        self.emit(out_vec_ty, InstKind::LocalGet(out_local), span)
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_combinator_fold(
        &mut self,
        col_val: ValueId,
        is_slice: bool,
        elem_ty: IrType,
        init_val: ValueId,
        fn_val: ValueId,
        acc_ty: IrType,
        span: Span,
    ) -> ValueId {
        let acc_local = self.alloc_local("__fold_acc".to_string(), acc_ty.clone(), true, false, span);
        self.emit(IrType::Unit, InstKind::LocalSet(acc_local, init_val), span);

        let len_v = if is_slice {
            self.emit(IrType::I64, InstKind::SliceLen(col_val), span)
        } else {
            self.emit(IrType::I64, InstKind::VecLen(col_val), span)
        };
        let idx_local = self.alloc_local("__fold_i".to_string(), IrType::I64, true, false, span);
        let len_local = self.alloc_local("__fold_len".to_string(), IrType::I64, false, false, span);
        let zero = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(len_local, len_v), span);

        let header_bb = self.new_block();
        let body_bb = self.new_block();
        let exit_bb = self.new_block();
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(header_bb);
        let cur_i = self.emit(IrType::I64, InstKind::LocalGet(idx_local), span);
        let lim = self.emit(IrType::I64, InstKind::LocalGet(len_local), span);
        let cond = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, cur_i, lim), span);
        self.terminate(Terminator::Branch {
            cond,
            then_bb: body_bb,
            else_bb: exit_bb,
        });

        self.switch_to(body_bb);
        let cur_acc = self.emit(acc_ty.clone(), InstKind::LocalGet(acc_local), span);
        let elem = if is_slice {
            self.emit(
                elem_ty,
                InstKind::SliceGet {
                    slice: col_val,
                    index: cur_i,
                },
                span,
            )
        } else {
            self.emit(
                elem_ty,
                InstKind::VecGet {
                    vec: col_val,
                    index: cur_i,
                },
                span,
            )
        };
        let next_acc = self.emit(
            acc_ty.clone(),
            InstKind::CallIndirect {
                callee: fn_val,
                args: vec![cur_acc, elem],
            },
            span,
        );
        self.emit(IrType::Unit, InstKind::LocalSet(acc_local, next_acc), span);
        let one = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let next_i = self.emit(IrType::I64, InstKind::IntAdd(cur_i, one), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_local, next_i), span);
        self.terminate(Terminator::Jump(header_bb));

        self.switch_to(exit_bb);
        self.emit(acc_ty, InstKind::LocalGet(acc_local), span)
    }

    /// Lowers `TaskGroup<T>::run()` into a deterministic structured-concurrency CFG
    /// enforcing default `fail_fast` sibling cancellation, mandatory cleanup teardown wait,
    /// and preservation of all secondary sibling/cleanup errors (`VELO-SPEC-018`).
    fn lower_task_group_run(
        &mut self,
        g_val: ValueId,
        g_sid: StructId,
        report_ir_ty: IrType,
        span: Span,
    ) -> ValueId {
        let IrType::Struct(r_sid) = report_ir_ty else {
            return self.emit(IrType::Unit, InstKind::ConstUnit, span);
        };
        let works_ty = self.module.structs[g_sid.0 as usize].fields[2].1.clone();
        let cleanups_ty = self.module.structs[g_sid.0 as usize].fields[3].1.clone();
        let work_fn_ty = match &works_ty {
            IrType::Vec(e) => e.as_ref().clone(),
            _ => IrType::Unit,
        };
        let work_ret_ty = match &work_fn_ty {
            IrType::Fn { return_type, .. } => return_type.as_ref().clone(),
            _ => IrType::Unit,
        };
        let elem_t_ty = match &work_ret_ty {
            IrType::Result(ok, _) => ok.as_ref().clone(),
            _ => IrType::Unit,
        };
        let opt_cleanup_ty = match &cleanups_ty {
            IrType::Vec(e) => e.as_ref().clone(),
            _ => IrType::Unit,
        };
        let cleanup_fn_ty = match &opt_cleanup_ty {
            IrType::Option(e) => e.as_ref().clone(),
            _ => IrType::Unit,
        };
        let cleanup_ret_ty = IrType::Result(Box::new(IrType::Unit), Box::new(IrType::Error));
        let vec_t_ty = IrType::Vec(Box::new(elem_t_ty.clone()));
        let opt_err_ty = IrType::Option(Box::new(IrType::Error));
        let vec_err_ty = IrType::Vec(Box::new(IrType::Error));

        // Extract TaskGroup fields into locals
        let policy_v = self.emit(
            IrType::I64,
            InstKind::FieldGet {
                base: g_val,
                field_index: 0,
            },
            span,
        );
        let token_v = self.emit(
            IrType::CancelToken,
            InstKind::FieldGet {
                base: g_val,
                field_index: 1,
            },
            span,
        );
        let works_v = self.emit(
            works_ty.clone(),
            InstKind::FieldGet {
                base: g_val,
                field_index: 2,
            },
            span,
        );
        let cleanups_v = self.emit(
            cleanups_ty.clone(),
            InstKind::FieldGet {
                base: g_val,
                field_index: 3,
            },
            span,
        );

        let policy_loc = self.alloc_local("__tg_pol".to_string(), IrType::I64, false, false, span);
        let token_loc =
            self.alloc_local("__tg_tok".to_string(), IrType::CancelToken, false, false, span);
        let works_loc = self.alloc_local("__tg_works".to_string(), works_ty.clone(), false, false, span);
        let cleanups_loc =
            self.alloc_local("__tg_cleanups".to_string(), cleanups_ty.clone(), false, false, span);
        let values_loc = self.alloc_local("__tg_vals".to_string(), vec_t_ty.clone(), true, false, span);
        let primary_loc =
            self.alloc_local("__tg_perr".to_string(), opt_err_ty.clone(), true, false, span);
        let secondary_loc =
            self.alloc_local("__tg_serrs".to_string(), vec_err_ty.clone(), true, false, span);
        let completed_loc =
            self.alloc_local("__tg_done".to_string(), IrType::I64, true, false, span);
        let cancelled_loc =
            self.alloc_local("__tg_canc".to_string(), IrType::I64, true, false, span);
        let cleanups_ran_loc =
            self.alloc_local("__tg_cran".to_string(), IrType::I64, true, false, span);
        let idx_loc = self.alloc_local("__tg_i".to_string(), IrType::I64, true, false, span);
        let n_loc = self.alloc_local("__tg_n".to_string(), IrType::I64, false, false, span);

        self.emit(IrType::Unit, InstKind::LocalSet(policy_loc, policy_v), span);
        self.emit(IrType::Unit, InstKind::LocalSet(token_loc, token_v), span);
        self.emit(IrType::Unit, InstKind::LocalSet(works_loc, works_v), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cleanups_loc, cleanups_v), span);

        let init_vals = self.emit(vec_t_ty.clone(), InstKind::VecNew(Vec::new()), span);
        self.emit(IrType::Unit, InstKind::LocalSet(values_loc, init_vals), span);
        let init_perr = self.emit(opt_err_ty.clone(), InstKind::MakeNone, span);
        self.emit(IrType::Unit, InstKind::LocalSet(primary_loc, init_perr), span);
        let init_serrs = self.emit(vec_err_ty.clone(), InstKind::VecNew(Vec::new()), span);
        self.emit(IrType::Unit, InstKind::LocalSet(secondary_loc, init_serrs), span);
        let zero = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(completed_loc, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cancelled_loc, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cleanups_ran_loc, zero), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_loc, zero), span);

        let works_ref0 = self.emit(
            IrType::Ref {
                mutable: false,
                inner: Box::new(works_ty.clone()),
            },
            InstKind::Borrow {
                local: works_loc,
                mutable: false,
            },
            span,
        );
        let len_v = self.emit(IrType::I64, InstKind::VecLen(works_ref0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(n_loc, len_v), span);
        let token = self.emit(IrType::CancelToken, InstKind::LocalGet(token_loc), span);
        let start = InstKind::BatchStart { calls: works_ref0, arg: token, len: len_v };
        let batch = self.emit(IrType::I64, start, span);

        // Phase 1: Task execution loop
        let cond_bb = self.new_block();
        let body_bb = self.new_block();
        let check_tok_bb = self.new_block();
        let skip_cancel_bb = self.new_block();
        let set_cancel_primary_bb = self.new_block();
        let exec_task_bb = self.new_block();
        let task_ok_bb = self.new_block();
        let task_err_bb = self.new_block();
        let record_primary_bb = self.new_block();
        let trip_cancel_bb = self.new_block();
        let record_secondary_bb = self.new_block();
        let count_cancelled_bb = self.new_block();
        let push_secondary_bb = self.new_block();
        let step_bb = self.new_block();

        // Phase 2: Mandatory cleanup teardown wait loop
        let cleanup_init_bb = self.new_block();
        let cleanup_cond_bb = self.new_block();
        let cleanup_body_bb = self.new_block();
        let run_cleanup_bb = self.new_block();
        let cleanup_err_bb = self.new_block();
        let push_cleanup_sec_bb = self.new_block();
        let set_cleanup_primary_bb = self.new_block();
        let cleanup_step_bb = self.new_block();
        let finish_bb = self.new_block();

        self.terminate(Terminator::Jump(cond_bb));

        // cond_bb
        self.switch_to(cond_bb);
        let cur_i = self.emit(IrType::I64, InstKind::LocalGet(idx_loc), span);
        let lim = self.emit(IrType::I64, InstKind::LocalGet(n_loc), span);
        let has_more = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, cur_i, lim), span);
        self.terminate(Terminator::Branch {
            cond: has_more,
            then_bb: body_bb,
            else_bb: cleanup_init_bb,
        });

        // body_bb: check fail_fast cancellation before launching sibling
        self.switch_to(body_bb);
        let pol = self.emit(IrType::I64, InstKind::LocalGet(policy_loc), span);
        let z0 = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        let is_ff = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Eq, pol, z0), span);
        self.terminate(Terminator::Branch {
            cond: is_ff,
            then_bb: check_tok_bb,
            else_bb: exec_task_bb,
        });

        self.switch_to(check_tok_bb);
        let tok_c = self.emit(IrType::CancelToken, InstKind::LocalGet(token_loc), span);
        let is_canc = self.emit(IrType::Bool, InstKind::CancelTokenIsCancelled(tok_c), span);
        self.terminate(Terminator::Branch {
            cond: is_canc,
            then_bb: skip_cancel_bb,
            else_bb: exec_task_bb,
        });

        // skip_cancel_bb: sibling cancelled under fail_fast
        self.switch_to(skip_cancel_bb);
        let old_canc = self.emit(IrType::I64, InstKind::LocalGet(cancelled_loc), span);
        let one_c = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let new_canc = self.emit(IrType::I64, InstKind::IntAdd(old_canc, one_c), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cancelled_loc, new_canc), span);
        let pe_chk = self.emit(opt_err_ty.clone(), InstKind::LocalGet(primary_loc), span);
        let has_p0 = self.emit(IrType::Bool, InstKind::OptionIsSome(pe_chk), span);
        self.terminate(Terminator::Branch {
            cond: has_p0,
            then_bb: step_bb,
            else_bb: set_cancel_primary_bb,
        });

        self.switch_to(set_cancel_primary_bb);
        let ce0 = self.emit(
            IrType::Error,
            InstKind::ConstError(AbiStatus::TaskCancelled as i32),
            span,
        );
        let some_ce0 = self.emit(opt_err_ty.clone(), InstKind::MakeSome(ce0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(primary_loc, some_ce0), span);
        self.terminate(Terminator::Jump(step_bb));

        // exec_task_bb: run works[idx](token)
        self.switch_to(exec_task_bb);
        let wref = self.emit(
            IrType::Ref {
                mutable: false,
                inner: Box::new(works_ty),
            },
            InstKind::Borrow {
                local: works_loc,
                mutable: false,
            },
            span,
        );
        let i_now = self.emit(IrType::I64, InstKind::LocalGet(idx_loc), span);
        let work_fn = self.emit(
            work_fn_ty,
            InstKind::VecGet {
                vec: wref,
                index: i_now,
            },
            span,
        );
        let tok_arg = self.emit(IrType::CancelToken, InstKind::LocalGet(token_loc), span);
        self.emit(IrType::Unit, InstKind::BatchNext { batch, index: i_now }, span);
        let task_res = self.emit(
            work_ret_ty,
            InstKind::CallIndirect {
                callee: work_fn,
                args: vec![tok_arg],
            },
            span,
        );
        let is_ok = self.emit(IrType::Bool, InstKind::ResultIsOk(task_res), span);
        self.terminate(Terminator::Branch {
            cond: is_ok,
            then_bb: task_ok_bb,
            else_bb: task_err_bb,
        });

        // task_ok_bb
        self.switch_to(task_ok_bb);
        let ok_val = self.emit(elem_t_ty, InstKind::ResultUnwrap(task_res), span);
        let vals_ref = self.emit(
            IrType::Ref {
                mutable: true,
                inner: Box::new(vec_t_ty.clone()),
            },
            InstKind::Borrow {
                local: values_loc,
                mutable: true,
            },
            span,
        );
        self.emit(
            IrType::Unit,
            InstKind::VecPush {
                vec: vals_ref,
                value: ok_val,
            },
            span,
        );
        let old_done = self.emit(IrType::I64, InstKind::LocalGet(completed_loc), span);
        let one_d = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let new_done = self.emit(IrType::I64, InstKind::IntAdd(old_done, one_d), span);
        self.emit(IrType::Unit, InstKind::LocalSet(completed_loc, new_done), span);
        self.terminate(Terminator::Jump(step_bb));

        // task_err_bb
        self.switch_to(task_err_bb);
        let err_val = self.emit(IrType::Error, InstKind::ResultUnwrapErr(task_res), span);
        let pe1 = self.emit(opt_err_ty.clone(), InstKind::LocalGet(primary_loc), span);
        let has_p1 = self.emit(IrType::Bool, InstKind::OptionIsSome(pe1), span);
        self.terminate(Terminator::Branch {
            cond: has_p1,
            then_bb: record_secondary_bb,
            else_bb: record_primary_bb,
        });

        // record_primary_bb
        self.switch_to(record_primary_bb);
        let some_e = self.emit(opt_err_ty.clone(), InstKind::MakeSome(err_val), span);
        self.emit(IrType::Unit, InstKind::LocalSet(primary_loc, some_e), span);
        let pol2 = self.emit(IrType::I64, InstKind::LocalGet(policy_loc), span);
        let z1 = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        let is_ff2 = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Eq, pol2, z1), span);
        self.terminate(Terminator::Branch {
            cond: is_ff2,
            then_bb: trip_cancel_bb,
            else_bb: step_bb,
        });

        self.switch_to(trip_cancel_bb);
        let tok_trip = self.emit(IrType::CancelToken, InstKind::LocalGet(token_loc), span);
        self.emit(IrType::Unit, InstKind::CancelTokenCancel(tok_trip), span);
        self.terminate(Terminator::Jump(step_bb));

        // record_secondary_bb
        self.switch_to(record_secondary_bb);
        let ecode = self.emit(IrType::I64, InstKind::ErrorCode(err_val), span);
        let tc_code = self.emit(
            IrType::I64,
            InstKind::ConstInt(AbiStatus::TaskCancelled as i64),
            span,
        );
        let is_tc = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Eq, ecode, tc_code), span);
        self.terminate(Terminator::Branch {
            cond: is_tc,
            then_bb: count_cancelled_bb,
            else_bb: push_secondary_bb,
        });

        self.switch_to(count_cancelled_bb);
        let oc2 = self.emit(IrType::I64, InstKind::LocalGet(cancelled_loc), span);
        let o2 = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let nc2 = self.emit(IrType::I64, InstKind::IntAdd(oc2, o2), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cancelled_loc, nc2), span);
        self.terminate(Terminator::Jump(step_bb));

        self.switch_to(push_secondary_bb);
        let sec_ref1 = self.emit(
            IrType::Ref {
                mutable: true,
                inner: Box::new(vec_err_ty.clone()),
            },
            InstKind::Borrow {
                local: secondary_loc,
                mutable: true,
            },
            span,
        );
        self.emit(
            IrType::Unit,
            InstKind::VecPush {
                vec: sec_ref1,
                value: err_val,
            },
            span,
        );
        self.terminate(Terminator::Jump(step_bb));

        // step_bb
        self.switch_to(step_bb);
        let i_prev = self.emit(IrType::I64, InstKind::LocalGet(idx_loc), span);
        let one_s = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let i_next = self.emit(IrType::I64, InstKind::IntAdd(i_prev, one_s), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_loc, i_next), span);
        self.terminate(Terminator::Jump(cond_bb));

        // Phase 2: cleanup_init_bb -> run all registered cleanup hooks deterministically
        self.switch_to(cleanup_init_bb);
        self.emit(IrType::Unit, InstKind::BatchEnd(batch), span);
        let z_cl = self.emit(IrType::I64, InstKind::ConstInt(0), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_loc, z_cl), span);
        self.terminate(Terminator::Jump(cleanup_cond_bb));

        self.switch_to(cleanup_cond_bb);
        let ci = self.emit(IrType::I64, InstKind::LocalGet(idx_loc), span);
        let clim = self.emit(IrType::I64, InstKind::LocalGet(n_loc), span);
        let cmore = self.emit(IrType::Bool, InstKind::IntCmp(CmpOp::Lt, ci, clim), span);
        self.terminate(Terminator::Branch {
            cond: cmore,
            then_bb: cleanup_body_bb,
            else_bb: finish_bb,
        });

        self.switch_to(cleanup_body_bb);
        let cref = self.emit(
            IrType::Ref {
                mutable: false,
                inner: Box::new(cleanups_ty),
            },
            InstKind::Borrow {
                local: cleanups_loc,
                mutable: false,
            },
            span,
        );
        let opt_c = self.emit(
            opt_cleanup_ty,
            InstKind::VecGet {
                vec: cref,
                index: ci,
            },
            span,
        );
        let has_c = self.emit(IrType::Bool, InstKind::OptionIsSome(opt_c), span);
        self.terminate(Terminator::Branch {
            cond: has_c,
            then_bb: run_cleanup_bb,
            else_bb: cleanup_step_bb,
        });

        self.switch_to(run_cleanup_bb);
        let cfn = self.emit(cleanup_fn_ty, InstKind::OptionUnwrap(opt_c), span);
        let cres = self.emit(
            cleanup_ret_ty,
            InstKind::CallIndirect {
                callee: cfn,
                args: Vec::new(),
            },
            span,
        );
        let old_cr = self.emit(IrType::I64, InstKind::LocalGet(cleanups_ran_loc), span);
        let one_cr = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let new_cr = self.emit(IrType::I64, InstKind::IntAdd(old_cr, one_cr), span);
        self.emit(IrType::Unit, InstKind::LocalSet(cleanups_ran_loc, new_cr), span);
        let c_is_err = self.emit(IrType::Bool, InstKind::ResultIsErr(cres), span);
        self.terminate(Terminator::Branch {
            cond: c_is_err,
            then_bb: cleanup_err_bb,
            else_bb: cleanup_step_bb,
        });

        self.switch_to(cleanup_err_bb);
        let cerr = self.emit(IrType::Error, InstKind::ResultUnwrapErr(cres), span);
        let pe2 = self.emit(opt_err_ty.clone(), InstKind::LocalGet(primary_loc), span);
        let has_p2 = self.emit(IrType::Bool, InstKind::OptionIsSome(pe2), span);
        self.terminate(Terminator::Branch {
            cond: has_p2,
            then_bb: push_cleanup_sec_bb,
            else_bb: set_cleanup_primary_bb,
        });

        self.switch_to(push_cleanup_sec_bb);
        let sec_ref2 = self.emit(
            IrType::Ref {
                mutable: true,
                inner: Box::new(vec_err_ty.clone()),
            },
            InstKind::Borrow {
                local: secondary_loc,
                mutable: true,
            },
            span,
        );
        self.emit(
            IrType::Unit,
            InstKind::VecPush {
                vec: sec_ref2,
                value: cerr,
            },
            span,
        );
        self.terminate(Terminator::Jump(cleanup_step_bb));

        self.switch_to(set_cleanup_primary_bb);
        let some_ce = self.emit(opt_err_ty.clone(), InstKind::MakeSome(cerr), span);
        self.emit(IrType::Unit, InstKind::LocalSet(primary_loc, some_ce), span);
        self.terminate(Terminator::Jump(cleanup_step_bb));

        self.switch_to(cleanup_step_bb);
        let ci_prev = self.emit(IrType::I64, InstKind::LocalGet(idx_loc), span);
        let one_cs = self.emit(IrType::I64, InstKind::ConstInt(1), span);
        let ci_next = self.emit(IrType::I64, InstKind::IntAdd(ci_prev, one_cs), span);
        self.emit(IrType::Unit, InstKind::LocalSet(idx_loc, ci_next), span);
        self.terminate(Terminator::Jump(cleanup_cond_bb));

        // finish_bb: assemble TaskReport<T>
        self.switch_to(finish_bb);
        let f_pol = self.emit(IrType::I64, InstKind::LocalGet(policy_loc), span);
        let f_vals = self.emit(vec_t_ty, InstKind::LocalGet(values_loc), span);
        let f_perr = self.emit(opt_err_ty, InstKind::LocalGet(primary_loc), span);
        let f_serrs = self.emit(vec_err_ty, InstKind::LocalGet(secondary_loc), span);
        let f_done = self.emit(IrType::I64, InstKind::LocalGet(completed_loc), span);
        let f_canc = self.emit(IrType::I64, InstKind::LocalGet(cancelled_loc), span);
        let f_cran = self.emit(IrType::I64, InstKind::LocalGet(cleanups_ran_loc), span);
        self.emit(
            report_ir_ty,
            InstKind::StructNew {
                struct_id: r_sid,
                fields: vec![f_pol, f_vals, f_perr, f_serrs, f_done, f_canc, f_cran],
            },
            span,
        )
    }

    /// Lowers a `match` expression into an explicit CFG decision chain.
    fn lower_match(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
        ir_ty: IrType,
        span: Span,
    ) -> ValueId {
        let scrut_val = self.lower_expr(scrutinee);
        let raw_scrut_ty = self.expr_ir_type(scrutinee.id);
        let deref_scrut_ty = match &raw_scrut_ty {
            IrType::Ref { inner, .. } => inner.as_ref().clone(),
            other => other.clone(),
        };

        let tag_val = if matches!(deref_scrut_ty, IrType::Enum(_)) {
            Some(self.emit(IrType::I64, InstKind::EnumTag(scrut_val), scrutinee.span))
        } else {
            None
        };

        let res_local = if ir_ty != IrType::Unit {
            Some(self.alloc_local("__match_res".to_string(), ir_ty.clone(), true, false, span))
        } else {
            None
        };
        let join_bb = self.new_block();
        let mut any_fell_through = false;

        for arm in arms {
            let body_bb = self.new_block();
            let is_catch_all = matches!(
                arm.pattern.kind,
                ast::PatternKind::Wildcard | ast::PatternKind::Binding(_)
            );

            let next_check_bb = if is_catch_all {
                self.terminate(Terminator::Jump(body_bb));
                None
            } else {
                let cond = match &arm.pattern.kind {
                    ast::PatternKind::Bool(b) => {
                        let cb = self.emit(IrType::Bool, InstKind::ConstBool(*b), arm.pattern.span);
                        self.emit(IrType::Bool, InstKind::BoolEq(scrut_val, cb), arm.pattern.span)
                    }
                    ast::PatternKind::Int(n) => {
                        let pat_ty = if deref_scrut_ty.is_int() {
                            deref_scrut_ty.clone()
                        } else {
                            IrType::I64
                        };
                        let cn = self.emit(pat_ty, InstKind::ConstInt(*n), arm.pattern.span);
                        self.emit(
                            IrType::Bool,
                            InstKind::IntCmp(CmpOp::Eq, scrut_val, cn),
                            arm.pattern.span,
                        )
                    }
                    ast::PatternKind::String(s) => {
                        let sid = self.module.intern_string(s.clone());
                        let cs =
                            self.emit(IrType::String, InstKind::ConstString(sid), arm.pattern.span);
                        self.emit(IrType::Bool, InstKind::StrEq(scrut_val, cs), arm.pattern.span)
                    }
                    ast::PatternKind::None => {
                        let is_s = self.emit(
                            IrType::Bool,
                            InstKind::OptionIsSome(scrut_val),
                            arm.pattern.span,
                        );
                        self.emit(IrType::Bool, InstKind::BoolNot(is_s), arm.pattern.span)
                    }
                    ast::PatternKind::Some(_) => self.emit(
                        IrType::Bool,
                        InstKind::OptionIsSome(scrut_val),
                        arm.pattern.span,
                    ),
                    ast::PatternKind::Ok(_) => self.emit(
                        IrType::Bool,
                        InstKind::ResultIsOk(scrut_val),
                        arm.pattern.span,
                    ),
                    ast::PatternKind::Err(_) => self.emit(
                        IrType::Bool,
                        InstKind::ResultIsErr(scrut_val),
                        arm.pattern.span,
                    ),
                    ast::PatternKind::Variant { .. } => {
                        let v_idx = self
                            .checked
                            .resolved_enum_variants
                            .get(&arm.pattern.id)
                            .map(|(_, idx)| *idx)
                            .unwrap_or(0);
                        let tv = tag_val.unwrap_or_else(|| {
                            self.emit(IrType::I64, InstKind::ConstInt(0), arm.pattern.span)
                        });
                        let cv = self.emit(
                            IrType::I64,
                            InstKind::ConstInt(v_idx as i64),
                            arm.pattern.span,
                        );
                        self.emit(
                            IrType::Bool,
                            InstKind::IntCmp(CmpOp::Eq, tv, cv),
                            arm.pattern.span,
                        )
                    }
                    ast::PatternKind::Wildcard | ast::PatternKind::Binding(_) => unreachable!(),
                };
                let next_bb = self.new_block();
                self.terminate(Terminator::Branch {
                    cond,
                    then_bb: body_bb,
                    else_bb: next_bb,
                });
                Some(next_bb)
            };

            // Emit arm body with pattern bindings
            self.switch_to(body_bb);
            match &arm.pattern.kind {
                ast::PatternKind::Binding(b) => {
                    if let Some(ident) = &b.name
                        && let Some(&sym_id) = self.resolution.node_symbols.get(&b.id)
                    {
                        let lid = self.alloc_local(
                            ident.name.clone(),
                            raw_scrut_ty.clone(),
                            false,
                            false,
                            ident.span,
                        );
                        self.sym_to_local.insert(sym_id, lid);
                        self.emit(IrType::Unit, InstKind::LocalSet(lid, scrut_val), b.span);
                    }
                }
                ast::PatternKind::Some(b) => {
                    if let Some(ident) = &b.name
                        && let Some(&sym_id) = self.resolution.node_symbols.get(&b.id)
                    {
                        let inner_ty = match &deref_scrut_ty {
                            IrType::Option(inner) => inner.as_ref().clone(),
                            _ => IrType::Unit,
                        };
                        let val =
                            self.emit(inner_ty.clone(), InstKind::OptionUnwrap(scrut_val), b.span);
                        let lid =
                            self.alloc_local(ident.name.clone(), inner_ty, false, false, ident.span);
                        self.sym_to_local.insert(sym_id, lid);
                        self.emit(IrType::Unit, InstKind::LocalSet(lid, val), b.span);
                    }
                }
                ast::PatternKind::Ok(b) => {
                    if let Some(ident) = &b.name
                        && let Some(&sym_id) = self.resolution.node_symbols.get(&b.id)
                    {
                        let ok_ty = match &deref_scrut_ty {
                            IrType::Result(ok, _) => ok.as_ref().clone(),
                            _ => IrType::Unit,
                        };
                        let val =
                            self.emit(ok_ty.clone(), InstKind::ResultUnwrap(scrut_val), b.span);
                        let lid =
                            self.alloc_local(ident.name.clone(), ok_ty, false, false, ident.span);
                        self.sym_to_local.insert(sym_id, lid);
                        self.emit(IrType::Unit, InstKind::LocalSet(lid, val), b.span);
                    }
                }
                ast::PatternKind::Err(b) => {
                    if let Some(ident) = &b.name
                        && let Some(&sym_id) = self.resolution.node_symbols.get(&b.id)
                    {
                        let err_ty = match &deref_scrut_ty {
                            IrType::Result(_, err) => err.as_ref().clone(),
                            _ => IrType::Error,
                        };
                        let val = self.emit(
                            err_ty.clone(),
                            InstKind::ResultUnwrapErr(scrut_val),
                            b.span,
                        );
                        let lid =
                            self.alloc_local(ident.name.clone(), err_ty, false, false, ident.span);
                        self.sym_to_local.insert(sym_id, lid);
                        self.emit(IrType::Unit, InstKind::LocalSet(lid, val), b.span);
                    }
                }
                ast::PatternKind::Variant { bindings, .. } => {
                    if let Some((ename, v_idx)) =
                        self.checked.resolved_enum_variants.get(&arm.pattern.id)
                    {
                        let eid = self.enum_ids[ename];
                        let field_tys = self.module.enums[eid.0 as usize].variants[*v_idx as usize]
                            .fields
                            .clone();
                        for (f_idx, (b, fty)) in bindings.iter().zip(field_tys).enumerate() {
                            if let Some(ident) = &b.name
                                && let Some(&sym_id) = self.resolution.node_symbols.get(&b.id)
                            {
                                let val = self.emit(
                                    fty.clone(),
                                    InstKind::EnumField {
                                        base: scrut_val,
                                        variant: *v_idx,
                                        field_index: f_idx as u32,
                                    },
                                    b.span,
                                );
                                let lid = self.alloc_local(
                                    ident.name.clone(),
                                    fty,
                                    false,
                                    false,
                                    ident.span,
                                );
                                self.sym_to_local.insert(sym_id, lid);
                                self.emit(IrType::Unit, InstKind::LocalSet(lid, val), b.span);
                            }
                        }
                    }
                }
                _ => {}
            }

            let body_v = self.lower_expr(&arm.body);
            if !self.is_current_terminated() {
                any_fell_through = true;
                if let Some(rl) = res_local {
                    self.emit(IrType::Unit, InstKind::LocalSet(rl, body_v), arm.body.span);
                }
                self.terminate(Terminator::Jump(join_bb));
            }

            if let Some(next_bb) = next_check_bb {
                self.switch_to(next_bb);
            } else {
                break;
            }
        }

        // Unreachable fallback if no catch-all arm matched (exhaustiveness already checked statically)
        if !self.is_current_terminated() {
            self.terminate(Terminator::Trap(AbiStatus::AssertionFailed));
        }

        self.switch_to(join_bb);
        if !any_fell_through {
            self.terminate(Terminator::Trap(AbiStatus::AssertionFailed));
            return self.emit(IrType::Unit, InstKind::ConstUnit, span);
        }
        if let Some(rl) = res_local {
            self.emit(ir_ty, InstKind::LocalGet(rl), span)
        } else {
            self.emit(IrType::Unit, InstKind::ConstUnit, span)
        }
    }

    /// Borrows `receiver` mutably when it is a local or field path (used for `Vec::push`/`pop`).
    fn lower_mut_borrowed_base(&mut self, receiver: &ast::Expr) -> ValueId {
        if let Some((local, path)) = self.resolve_place_expr(receiver) {
            let recv_ty = self.expr_ir_type(receiver.id);
            let inner = match recv_ty {
                IrType::Ref { inner, .. } => *inner,
                other => other,
            };
            let ref_ty = IrType::Ref {
                mutable: true,
                inner: Box::new(inner),
            };
            if path.is_empty() {
                return self.emit(
                    ref_ty,
                    InstKind::Borrow {
                        local,
                        mutable: true,
                    },
                    receiver.span,
                );
            }
            return self.emit(
                ref_ty,
                InstKind::BorrowField {
                    local,
                    path,
                    mutable: true,
                },
                receiver.span,
            );
        }
        if let Some(r) = self.lower_element_ref(receiver, true) {
            return r;
        }
        self.lower_expr(receiver)
    }

    /// Reference to an element in place: `xs[i]`, `s.xs[i].f`, `xs[i][j]` (VELO-SPEC-047).
    /// `None` when `expr` does not go through the index of a `Vec` or slice variable.
    fn lower_element_ref(&mut self, expr: &ast::Expr, mutable: bool) -> Option<ValueId> {
        let ref_to = |ty: IrType| {
            let inner = if let IrType::Ref { inner, .. } = ty { inner } else { Box::new(ty) };
            IrType::Ref { mutable, inner }
        };
        // Fields read from the element: `xs[i].f.0`.
        let mut fields: Vec<&ast::Expr> = Vec::new();
        let mut cur = expr;
        while let ast::ExprKind::Field { receiver, .. } | ast::ExprKind::TupleIndex { receiver, .. } =
            &cur.kind
        {
            fields.push(cur);
            cur = receiver;
        }
        let ast::ExprKind::Index { receiver, index } = &cur.kind else { return None };
        if !is_indexed_place(receiver) {
            return None;
        }
        let base_ty = match self.expr_ir_type(receiver.id) {
            IrType::Ref { inner, .. } => *inner,
            other => other,
        };
        let elem_ref = ref_to(self.expr_ir_type(cur.id));
        // The place itself has no effects, so the index can be evaluated first; it may read the
        // same collection.
        let index = self.lower_expr(index);
        let elem = match base_ty {
            IrType::Vec(_) => {
                let vec = if mutable {
                    self.lower_mut_borrowed_base(receiver)
                } else if self.resolve_place_expr(receiver).is_some() {
                    self.lower_borrowed_base(receiver)
                } else {
                    self.lower_element_ref(receiver, false)?
                };
                self.emit(elem_ref.clone(), InstKind::VecElemRef { vec, index }, cur.span)
            }
            IrType::MutSlice(_) => {
                let slice = self.lower_borrowed_base(receiver);
                self.emit(elem_ref.clone(), InstKind::SliceElemRef { slice, index }, cur.span)
            }
            IrType::Slice(_) => {
                let slice = self.lower_expr(receiver);
                self.emit(elem_ref.clone(), InstKind::SliceElemRef { slice, index }, cur.span)
            }
            _ => return None,
        };
        if fields.is_empty() {
            return Some(elem);
        }
        let mut path = Vec::with_capacity(fields.len());
        for f in fields.iter().rev() {
            path.push(match &f.kind {
                ast::ExprKind::Field { receiver, field } => {
                    let ty = self.expr_ir_type(receiver.id);
                    self.resolve_field_index(&ty, &field.name)
                }
                ast::ExprKind::TupleIndex { index, .. } => *index as u32,
                _ => unreachable!("only fields are collected"),
            });
        }
        let tmp = self.alloc_local("__elem_ref".to_string(), elem_ref, false, false, cur.span);
        self.emit(IrType::Unit, InstKind::LocalSet(tmp, elem), cur.span);
        let ty = ref_to(self.expr_ir_type(expr.id));
        Some(self.emit(ty, InstKind::BorrowField { local: tmp, path, mutable }, expr.span))
    }

    /// Borrows `receiver` when it is a local or field path so reading a field does not
    /// move an owned non-Copy aggregate or clone its bytes unnecessarily.
    fn lower_borrowed_base(&mut self, receiver: &ast::Expr) -> ValueId {
        if let Some((local, path)) = self.resolve_place_expr(receiver) {
            let recv_ty = self.expr_ir_type(receiver.id);
            let inner = match recv_ty {
                IrType::Ref { inner, .. } => *inner,
                other => other,
            };
            let ref_ty = IrType::Ref {
                mutable: false,
                inner: Box::new(inner),
            };
            if path.is_empty() {
                return self.emit(
                    ref_ty,
                    InstKind::Borrow {
                        local,
                        mutable: false,
                    },
                    receiver.span,
                );
            }
            return self.emit(
                ref_ty,
                InstKind::BorrowField {
                    local,
                    path,
                    mutable: false,
                },
                receiver.span,
            );
        }
        self.lower_expr(receiver)
    }
}

/// A variable, possibly followed by fields and indexes.
fn is_indexed_place(expr: &ast::Expr) -> bool {
    match &expr.kind {
        ast::ExprKind::Path { segments, .. } => segments.len() == 1,
        ast::ExprKind::Field { receiver, .. }
        | ast::ExprKind::TupleIndex { receiver, .. }
        | ast::ExprKind::Index { receiver, .. } => is_indexed_place(receiver),
        _ => false,
    }
}

fn map_cmp(op: ast::BinaryOp) -> Option<CmpOp> {
    match op {
        ast::BinaryOp::Eq => Some(CmpOp::Eq),
        ast::BinaryOp::Ne => Some(CmpOp::Ne),
        ast::BinaryOp::Lt => Some(CmpOp::Lt),
        ast::BinaryOp::Le => Some(CmpOp::Le),
        ast::BinaryOp::Gt => Some(CmpOp::Gt),
        ast::BinaryOp::Ge => Some(CmpOp::Ge),
        _ => None,
    }
}

/// Verification error reported by [`verify_module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrVerifyError {
    pub function: String,
    pub message: String,
}

impl fmt::Display for IrVerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IR verify error in `{}`: {}", self.function, self.message)
    }
}

/// Mandatory VELO IR invariant verifier (VELO-SPEC-005 §4).
///
/// Must pass before any optimization or code generation.
pub fn verify_module(module: &IrModule) -> Result<(), Vec<IrVerifyError>> {
    let mut errors = Vec::new();
    if module.ir_version != VELO_IR_VERSION {
        errors.push(IrVerifyError {
            function: "<module>".into(),
            message: format!(
                "unsupported IR version {:?}, expected {:?}",
                module.ir_version, VELO_IR_VERSION
            ),
        });
    }

    for func in &module.functions {
        verify_function(module, func, &mut errors);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn verify_function(module: &IrModule, func: &IrFunction, errors: &mut Vec<IrVerifyError>) {
    if func.blocks.is_empty() {
        errors.push(IrVerifyError {
            function: func.name.clone(),
            message: "function has no basic blocks".into(),
        });
        return;
    }

    let mut val_types: HashMap<ValueId, IrType> = HashMap::new();
    let mut seen_vals: HashSet<ValueId> = HashSet::new();
    let block_count = func.blocks.len() as u32;

    for bb in &func.blocks {
        for inst in &bb.instructions {
            if !seen_vals.insert(inst.result) {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("SSA violation: duplicate definition of v{}", inst.result.0),
                });
            }
            verify_inst(module, func, inst, &val_types, errors);
            val_types.insert(inst.result, inst.ty.clone());
        }

        match &bb.terminator {
            None => errors.push(IrVerifyError {
                function: func.name.clone(),
                message: format!("basic block bb{} is missing a terminator", bb.id.0),
            }),
            Some(Terminator::Jump(target)) => {
                if target.0 >= block_count {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("jump target bb{} does not exist", target.0),
                    });
                }
            }
            Some(Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            }) => {
                match val_types.get(cond) {
                    Some(IrType::Bool) => {}
                    Some(other) => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("branch condition v{} has type `{other}`, expected `bool`", cond.0),
                    }),
                    None => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("branch condition v{} used before definition", cond.0),
                    }),
                }
                if then_bb.0 >= block_count || else_bb.0 >= block_count {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: "branch target block out of bounds".into(),
                    });
                }
            }
            Some(Terminator::Return(val)) => match val_types.get(val) {
                Some(ty) if *ty == func.return_type => {}
                Some(other) => errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!(
                        "return value v{} has type `{other}`, expected `{}`",
                        val.0, func.return_type
                    ),
                }),
                None => errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("return value v{} used before definition", val.0),
                }),
            },
            Some(Terminator::Trap(_)) => {}
        }
    }
}

fn require_val<'a>(
    func: &IrFunction,
    v: ValueId,
    val_types: &'a HashMap<ValueId, IrType>,
    errors: &mut Vec<IrVerifyError>,
) -> Option<&'a IrType> {
    if let Some(t) = val_types.get(&v) {
        Some(t)
    } else {
        errors.push(IrVerifyError {
            function: func.name.clone(),
            message: format!("SSA value v{} used before definition", v.0),
        });
        None
    }
}

fn verify_inst(
    module: &IrModule,
    func: &IrFunction,
    inst: &Instruction,
    val_types: &HashMap<ValueId, IrType>,
    errors: &mut Vec<IrVerifyError>,
) {
    match &inst.kind {
        InstKind::ConstString(sid) => {
            if (sid.0 as usize) >= module.strings.len() {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("string id {} out of bounds", sid.0),
                });
            }
        }
        InstKind::LocalGet(lid) => {
            if (lid.0 as usize) >= func.locals.len() {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("local {} out of bounds", lid.0),
                });
            }
        }
        InstKind::Borrow { local, mutable } => {
            if let Some(loc) = func.locals.get(local.0 as usize) {
                let (inner_ty, can_mut) = match &loc.ty {
                    IrType::Ref {
                        mutable: orig_mut,
                        inner,
                    } => (inner.as_ref().clone(), *orig_mut),
                    other => (other.clone(), true),
                };
                if *mutable && !can_mut {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "cannot mutably re-borrow immutable reference `{}`",
                            loc.name
                        ),
                    });
                }
                let expected = IrType::Ref {
                    mutable: *mutable,
                    inner: Box::new(inner_ty),
                };
                if inst.ty != expected {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "borrow type mismatch: expected `{expected}`, found `{}`",
                            inst.ty
                        ),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("borrow target local {} out of bounds", local.0),
                });
            }
        }
        InstKind::BorrowField {
            local,
            path,
            mutable,
        } => {
            if let Some(loc) = func.locals.get(local.0 as usize) {
                let mut cur = loc.ty.clone();
                let mut ok = true;
                for &idx in path {
                    if let Some(next) = module.field_type_at(&cur, idx) {
                        cur = next;
                    } else {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "borrow_field index {idx} out of bounds on `{cur}`"
                            ),
                        });
                        ok = false;
                        break;
                    }
                }
                if ok {
                    let expected = IrType::Ref {
                        mutable: *mutable,
                        inner: Box::new(cur),
                    };
                    if inst.ty != expected {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "borrow_field type mismatch: expected `{expected}`, found `{}`",
                                inst.ty
                            ),
                        });
                    }
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("borrow_field target local {} out of bounds", local.0),
                });
            }
        }
        InstKind::StructNew { struct_id, fields } => {
            if let Some(def) = module.structs.get(struct_id.0 as usize) {
                if inst.ty != IrType::Struct(*struct_id) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "struct_new result type mismatch: expected `struct#{}`, found `{}`",
                            struct_id.0, inst.ty
                        ),
                    });
                }
                if fields.len() != def.fields.len() {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "struct_new `{}` arity mismatch: expected {}, found {}",
                            def.name,
                            def.fields.len(),
                            fields.len()
                        ),
                    });
                }
                for (fv, (fname, fty)) in fields.iter().zip(def.fields.iter()) {
                    if let Some(vt) = require_val(func, *fv, val_types, errors)
                        && vt != fty
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "struct_new `{}` field `{fname}` mismatch: expected `{fty}`, found `{vt}`",
                                def.name
                            ),
                        });
                    }
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("struct_new references invalid StructId({})", struct_id.0),
                });
            }
        }
        InstKind::TupleNew(elems) => {
            let mut elem_tys = Vec::with_capacity(elems.len());
            for e in elems {
                if let Some(vt) = require_val(func, *e, val_types, errors) {
                    elem_tys.push(vt.clone());
                }
            }
            if elem_tys.len() == elems.len() && inst.ty != IrType::Tuple(elem_tys) {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("tuple_new result type `{}` does not match element types", inst.ty),
                });
            }
        }
        InstKind::FieldGet { base, field_index } => {
            if let Some(bty) = require_val(func, *base, val_types, errors) {
                match module.field_type_at(bty, *field_index) {
                    Some(fty) if fty == inst.ty => {}
                    Some(fty) => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "field_get type mismatch: field is `{fty}`, instruction produces `{}`",
                            inst.ty
                        ),
                    }),
                    None => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "field_get index {} invalid for base type `{bty}`",
                            field_index
                        ),
                    }),
                }
            }
        }
        InstKind::FieldSet { local, path, value } => {
            if let Some(loc) = func.locals.get(local.0 as usize) {
                let is_mut = loc.mutable || matches!(loc.ty, IrType::Ref { mutable: true, .. });
                if !is_mut {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("field_set on immutable local `{}`", loc.name),
                    });
                }
                let mut cur = loc.ty.clone();
                let mut ok = true;
                for &idx in path {
                    if let Some(next) = module.field_type_at(&cur, idx) {
                        cur = next;
                    } else {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!("field_set index {idx} out of bounds on `{cur}`"),
                        });
                        ok = false;
                        break;
                    }
                }
                if ok
                    && let Some(vt) = require_val(func, *value, val_types, errors)
                    && *vt != cur
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "field_set value mismatch: target field is `{cur}`, value is `{vt}`"
                        ),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("field_set local {} out of bounds", local.0),
                });
            }
        }
        InstKind::ResultUnwrapErr(res) => {
            if let Some(rt) = require_val(func, *res, val_types, errors) {
                let deref = match rt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                match deref {
                    IrType::Result(_, err) if **err == inst.ty => {}
                    other => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("result_unwrap_err received `{other}`, expected `result<_, {}>`", inst.ty),
                    }),
                }
            }
        }
        InstKind::StrEq(a, b)
        | InstKind::StrConcat(a, b)
        | InstKind::StrContains(a, b)
        | InstKind::StrStartsWith(a, b)
        | InstKind::StrEndsWith(a, b)
        | InstKind::StrSplit { str_val: a, sep: b } => {
            for (label, v) in [("lhs", *a), ("rhs", *b)] {
                if let Some(t) = require_val(func, v, val_types, errors) {
                    let dt = match t {
                        IrType::Ref { inner, .. } => inner.as_ref(),
                        other => other,
                    };
                    if *dt != IrType::String {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!("string op {label} expected `str` or `&str`, found `{t}`"),
                        });
                    }
                }
            }
        }
        InstKind::ToStr(v) => {
            if let Some(t) = require_val(func, *v, val_types, errors)
                && !(t.is_int() || matches!(t, IrType::Bool | IrType::Decimal))
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("to_str expected an integer, `bool` or `decimal`, found `{t}`"),
                });
            }
        }
        InstKind::StrLen(s)
        | InstKind::StrTrim(s)
        | InstKind::StrToUpper(s)
        | InstKind::StrToLower(s)
        | InstKind::StrAsBytes(s)
        | InstKind::DecParse(s)
        | InstKind::Int64Parse(s) => {
            if let Some(t) = require_val(func, *s, val_types, errors) {
                let dt = match t {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if *dt != IrType::String {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("string/parse op expected `str` or `&str`, found `{t}`"),
                    });
                }
            }
        }
        InstKind::StrByteAt { str_val, index } => {
            if let Some(t) = require_val(func, *str_val, val_types, errors) {
                let dt = match t {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if *dt != IrType::String {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("str_byte_at expected `str` or `&str`, found `{t}`"),
                    });
                }
            }
            if let Some(it) = require_val(func, *index, val_types, errors)
                && *it != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("str_byte_at index expected `i64`, found `{it}`"),
                });
            }
        }
        InstKind::StrFromUtf8(bytes_v) => {
            if let Some(t) = require_val(func, *bytes_v, val_types, errors) {
                let dt = match t {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if *dt != IrType::Vec(Box::new(IrType::U8)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("str_from_utf8 expected `vec<u8>`, found `{t}`"),
                    });
                }
            }
        }
        InstKind::MapNew => {
            if let IrType::HashMap(k, _) = &inst.ty {
                if k.hash_key_kind().is_none() {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("map_new has unsupported key type `{k}`"),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("map_new result must be `hashmap<_, _>`, found `{}`", inst.ty),
                });
            }
        }
        InstKind::MapLen(m) | InstKind::MapKeys(m) | InstKind::MapValues(m) => {
            if let Some(mt) = require_val(func, *m, val_types, errors) {
                let deref = match mt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::HashMap(_, _)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("map op expected `hashmap<_, _>`, found `{mt}`"),
                    });
                }
            }
        }
        InstKind::MapInsert { map, key, value } => {
            if let Some(mt) = require_val(func, *map, val_types, errors) {
                let deref = match mt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::HashMap(kty, vty) = deref {
                    if let Some(kt) = require_val(func, *key, val_types, errors) {
                        let dk = match kt {
                            IrType::Ref { inner, .. } => inner.as_ref(),
                            other => other,
                        };
                        if dk != kty.as_ref() {
                            errors.push(IrVerifyError {
                                function: func.name.clone(),
                                message: format!("map_insert key mismatch: expected `{kty}`, found `{kt}`"),
                            });
                        }
                    }
                    if let Some(vt) = require_val(func, *value, val_types, errors)
                        && vt != vty.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!("map_insert value mismatch: expected `{vty}`, found `{vt}`"),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("map_insert expected `hashmap<_, _>`, found `{mt}`"),
                    });
                }
            }
        }
        InstKind::MapGet { map, key }
        | InstKind::MapContainsKey { map, key }
        | InstKind::MapRemove { map, key } => {
            if let Some(mt) = require_val(func, *map, val_types, errors) {
                let deref = match mt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::HashMap(kty, _) = deref {
                    if let Some(kt) = require_val(func, *key, val_types, errors) {
                        let dk = match kt {
                            IrType::Ref { inner, .. } => inner.as_ref(),
                            other => other,
                        };
                        if dk != kty.as_ref() {
                            errors.push(IrVerifyError {
                                function: func.name.clone(),
                                message: format!("map lookup key mismatch: expected `{kty}`, found `{kt}`"),
                            });
                        }
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("map lookup expected `hashmap<_, _>`, found `{mt}`"),
                    });
                }
            }
        }
        InstKind::VecNew(elems) => {
            if let IrType::Vec(elem_ty) = &inst.ty {
                for ev in elems {
                    if let Some(vt) = require_val(func, *ev, val_types, errors)
                        && vt != elem_ty.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "vec_new element mismatch: expected `{elem_ty}`, found `{vt}`"
                            ),
                        });
                    }
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("vec_new result must be `vec<_>`, found `{}`", inst.ty),
                });
            }
        }
        InstKind::VecLen(v) | InstKind::VecPop(v) => {
            if let Some(vt) = require_val(func, *v, val_types, errors) {
                let deref = match vt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Vec(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec op expected `vec<_>`, found `{vt}`"),
                    });
                }
            }
        }
        InstKind::VecPush { vec, value } => {
            if let Some(vt) = require_val(func, *vec, val_types, errors) {
                let deref = match vt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::Vec(elem_ty) = deref {
                    if let Some(et) = require_val(func, *value, val_types, errors)
                        && et != elem_ty.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "vec_push mismatch: expected `{elem_ty}`, found `{et}`"
                            ),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec_push expected `vec<_>`, found `{vt}`"),
                    });
                }
            }
        }
        InstKind::VecGet { vec, index } => {
            if let Some(vt) = require_val(func, *vec, val_types, errors) {
                let deref = match vt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                match deref {
                    IrType::Vec(elem_ty) if elem_ty.as_ref() == &inst.ty => {}
                    other => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "vec_get mismatch: base `{other}`, result `{}`",
                            inst.ty
                        ),
                    }),
                }
            }
            if let Some(it) = require_val(func, *index, val_types, errors)
                && *it != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("vec_get index must be `i64`, found `{it}`"),
                });
            }
        }
        InstKind::VecSet { vec, index, value } => {
            if let Some(vt) = require_val(func, *vec, val_types, errors) {
                let deref = match vt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::Vec(elem_ty) = deref {
                    if let Some(et) = require_val(func, *value, val_types, errors)
                        && et != elem_ty.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "vec_set mismatch: expected `{elem_ty}`, found `{et}`"
                            ),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec_set expected `vec<_>`, found `{vt}`"),
                    });
                }
            }
            if let Some(it) = require_val(func, *index, val_types, errors)
                && *it != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("vec_set index must be `i64`, found `{it}`"),
                });
            }
        }
        InstKind::VecElemRef { vec: base, index } | InstKind::SliceElemRef { slice: base, index } => {
            let elem = match &inst.ty {
                IrType::Ref { inner, .. } => inner.as_ref(),
                other => other,
            };
            let base_ok = require_val(func, *base, val_types, errors).is_none_or(|t| {
                let t = if let IrType::Ref { inner, .. } = t { inner.as_ref() } else { t };
                matches!(t, IrType::Vec(e) | IrType::Slice(e) | IrType::MutSlice(e) if e.as_ref() == elem)
            });
            let index_ok =
                require_val(func, *index, val_types, errors).is_none_or(|t| *t == IrType::I64);
            if !matches!(inst.ty, IrType::Ref { .. }) || !base_ok || !index_ok {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("element reference mismatch: result `{}`", inst.ty),
                });
            }
        }
        InstKind::VecCopy(v) => {
            if let Some(t) = require_val(func, *v, val_types, errors) {
                let t = if let IrType::Ref { inner, .. } = t { inner.as_ref() } else { t };
                if *t != inst.ty || !matches!(t, IrType::Vec(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec_copy mismatch: `{t}` into `{}`", inst.ty),
                    });
                }
            }
        }
        InstKind::VecSwap { vec, i, j } => {
            if let Some(vt) = require_val(func, *vec, val_types, errors) {
                let deref = match vt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Vec(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec_swap expected `vec<_>`, found `{vt}`"),
                    });
                }
            }
            for idx in [*i, *j] {
                if let Some(it) = require_val(func, idx, val_types, errors)
                    && *it != IrType::I64
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("vec_swap index must be `i64`, found `{it}`"),
                    });
                }
            }
        }
        InstKind::SliceSet { slice, index, value } => {
            if let Some(st) = require_val(func, *slice, val_types, errors) {
                let deref = match st {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::MutSlice(elem_ty) = deref {
                    if let Some(et) = require_val(func, *value, val_types, errors)
                        && et != elem_ty.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "slice_set mismatch: expected `{elem_ty}`, found `{et}`"
                            ),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("slice_set expected `mut_slice<_>`, found `{st}`"),
                    });
                }
            }
            if let Some(it) = require_val(func, *index, val_types, errors)
                && *it != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("slice_set index must be `i64`, found `{it}`"),
                });
            }
        }
        InstKind::SliceSwap { slice, i, j } => {
            if let Some(st) = require_val(func, *slice, val_types, errors) {
                let deref = match st {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::MutSlice(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("slice_swap expected `mut_slice<_>`, found `{st}`"),
                    });
                }
            }
            for idx in [*i, *j] {
                if let Some(it) = require_val(func, idx, val_types, errors)
                    && *it != IrType::I64
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("slice_swap index must be `i64`, found `{it}`"),
                    });
                }
            }
        }
        InstKind::SliceAsImmut(s) => {
            if let Some(st) = require_val(func, *s, val_types, errors) {
                let deref = match st {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::MutSlice(_) | IrType::Slice(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("slice_as_immut expected slice, found `{st}`"),
                    });
                }
            }
        }
        InstKind::BoxNew(v) => {
            if let IrType::Box(inner) = &inst.ty {
                if let Some(vt) = require_val(func, *v, val_types, errors)
                    && vt != inner.as_ref()
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("box_new mismatch: expected `{inner}`, found `{vt}`"),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("box_new result must be `box<_>`, found `{}`", inst.ty),
                });
            }
        }
        InstKind::BoxGet(b) | InstKind::BoxAsRef(b) => {
            if let Some(bt) = require_val(func, *b, val_types, errors) {
                let deref = match bt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Box(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("box op expected `box<_>`, found `{bt}`"),
                    });
                }
            }
        }
        InstKind::BoxSet { boxed, value } => {
            if let Some(bt) = require_val(func, *boxed, val_types, errors) {
                let deref = match bt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::Box(inner) = deref {
                    if let Some(vt) = require_val(func, *value, val_types, errors)
                        && vt != inner.as_ref()
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!("box_set mismatch: expected `{inner}`, found `{vt}`"),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("box_set expected `box<_>`, found `{bt}`"),
                    });
                }
            }
        }
        InstKind::MakeDynamicMoney { currency, amount } => {
            if let Some(ct) = require_val(func, *currency, val_types, errors)
                && *ct != IrType::String
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("make_dynamic_money currency must be `str`, found `{ct}`"),
                });
            }
            if let Some(at) = require_val(func, *amount, val_types, errors)
                && !at.is_decimal_like()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("make_dynamic_money amount must be decimal, found `{at}`"),
                });
            }
        }
        InstKind::DynamicMoneyCurrency(v) | InstKind::DynamicMoneyAmount(v) => {
            if let Some(dt) = require_val(func, *v, val_types, errors) {
                let deref = match dt {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if *deref != IrType::DynamicMoney {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("dynamic_money op expected `dyn_money`, found `{dt}`"),
                    });
                }
            }
        }
        InstKind::MakeSome(v) => {
            if let Some(vt) = require_val(func, *v, val_types, errors)
                && inst.ty != IrType::Option(Box::new(vt.clone()))
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("make_some mismatch: value `{vt}`, result `{}`", inst.ty),
                });
            }
        }
        InstKind::MakeNone => {
            if !matches!(inst.ty, IrType::Option(_)) {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("make_none result must be `option<_>`, found `{}`", inst.ty),
                });
            }
        }
        InstKind::OptionIsSome(v) => {
            if let Some(ot) = require_val(func, *v, val_types, errors) {
                let deref = match ot {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Option(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("option_is_some expected `option<_>`, found `{ot}`"),
                    });
                }
            }
        }
        InstKind::OptionUnwrap(v) => {
            if let Some(ot) = require_val(func, *v, val_types, errors) {
                let deref = match ot {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                match deref {
                    IrType::Option(inner) if **inner == inst.ty => {}
                    other => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "option_unwrap received `{other}`, expected `option<{}>`",
                            inst.ty
                        ),
                    }),
                }
            }
        }
        InstKind::EnumNew {
            enum_id,
            variant,
            fields,
        } => {
            if let Some(def) = module.enums.get(enum_id.0 as usize) {
                if inst.ty != IrType::Enum(*enum_id) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "enum_new result mismatch: expected `enum#{}`, found `{}`",
                            enum_id.0, inst.ty
                        ),
                    });
                }
                if let Some(vdef) = def.variants.get(*variant as usize) {
                    if fields.len() != vdef.fields.len() {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "enum_new `{}::{}` arity mismatch: expected {}, found {}",
                                def.name,
                                vdef.name,
                                vdef.fields.len(),
                                fields.len()
                            ),
                        });
                    }
                    for (fv, fty) in fields.iter().zip(vdef.fields.iter()) {
                        if let Some(vt) = require_val(func, *fv, val_types, errors)
                            && vt != fty
                        {
                            errors.push(IrVerifyError {
                                function: func.name.clone(),
                                message: format!(
                                    "enum_new `{}::{}` field type mismatch: expected `{fty}`, found `{vt}`",
                                    def.name, vdef.name
                                ),
                            });
                        }
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "enum_new variant index {variant} out of bounds for `{}`",
                            def.name
                        ),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("enum_new invalid EnumId({})", enum_id.0),
                });
            }
        }
        InstKind::EnumTag(v) => {
            if let Some(et) = require_val(func, *v, val_types, errors) {
                let deref = match et {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Enum(_)) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("enum_tag expected `enum`, found `{et}`"),
                    });
                }
            }
        }
        InstKind::EnumField {
            base,
            variant,
            field_index,
        } => {
            if let Some(et) = require_val(func, *base, val_types, errors) {
                let deref = match et {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if let IrType::Enum(eid) = deref
                    && let Some(def) = module.enums.get(eid.0 as usize)
                    && let Some(vdef) = def.variants.get(*variant as usize)
                    && let Some(fty) = vdef.fields.get(*field_index as usize)
                {
                    if *fty != inst.ty {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "enum_field mismatch: expected `{fty}`, instruction produces `{}`",
                                inst.ty
                            ),
                        });
                    }
                } else {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "enum_field invalid variant {variant} / field {field_index} on `{et}`"
                        ),
                    });
                }
            }
        }
        InstKind::LocalSet(lid, val) => {
            if let Some(local) = func.locals.get(lid.0 as usize) {
                if let Some(vt) = require_val(func, *val, val_types, errors)
                    && *vt != local.ty
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "local_set type mismatch for `{}`: local is `{}`, value is `{}`",
                            local.name, local.ty, vt
                        ),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("local {} out of bounds", lid.0),
                });
            }
        }
        InstKind::DecAdd(a, b)
        | InstKind::DecSub(a, b)
        | InstKind::DecMul(a, b)
        | InstKind::DecDivExact(a, b)
        | InstKind::DecCmp(_, a, b) => {
            if let Some(ta) = require_val(func, *a, val_types, errors)
                && !ta.is_decimal_like()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("decimal instruction received non-decimal lhs `{ta}`"),
                });
            }
            if let Some(tb) = require_val(func, *b, val_types, errors)
                && !tb.is_decimal_like()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("decimal instruction received non-decimal rhs `{tb}`"),
                });
            }
        }
        InstKind::IntAdd(a, b)
        | InstKind::IntSub(a, b)
        | InstKind::IntMul(a, b)
        | InstKind::IntDiv(a, b)
        | InstKind::IntRem(a, b)
        | InstKind::IntBitAnd(a, b)
        | InstKind::IntBitOr(a, b)
        | InstKind::IntBitXor(a, b)
        | InstKind::IntWrapAdd(a, b)
        | InstKind::IntWrapSub(a, b)
        | InstKind::IntWrapMul(a, b)
        | InstKind::IntCmp(_, a, b) => {
            let ta = require_val(func, *a, val_types, errors).cloned();
            let tb = require_val(func, *b, val_types, errors).cloned();
            if let Some(ta) = &ta
                && !ta.is_int()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int instruction received non-int `{ta}`"),
                });
            }
            if let Some(tb) = &tb
                && !tb.is_int()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int instruction received non-int `{tb}`"),
                });
            }
            if let (Some(ta), Some(tb)) = (ta, tb)
                && ta != tb
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int instruction type mismatch: `{ta}` vs `{tb}`"),
                });
            }
        }
        InstKind::IntShl(a, b)
        | InstKind::IntShr(a, b)
        | InstKind::IntRotL(a, b)
        | InstKind::IntRotR(a, b) => {
            if let Some(ta) = require_val(func, *a, val_types, errors)
                && !ta.is_int()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("shift/rotate instruction received non-int lhs `{ta}`"),
                });
            }
            if let Some(tb) = require_val(func, *b, val_types, errors)
                && *tb != IrType::U32
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("shift/rotate rhs expected `u32`, found `{tb}`"),
                });
            }
        }
        InstKind::IntNeg(a) | InstKind::IntBitNot(a) => {
            if let Some(ta) = require_val(func, *a, val_types, errors)
                && !ta.is_int()
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("unary int instruction received non-int `{ta}`"),
                });
            }
        }
        InstKind::IntCast {
            src,
            src_ty,
            dst_ty,
        }
        | InstKind::IntTryCast {
            src,
            src_ty,
            dst_ty,
        } => {
            if !src_ty.is_int() || !dst_ty.is_int() {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int cast requires integer types, got `{src_ty}` -> `{dst_ty}`"),
                });
            }
            if let Some(ta) = require_val(func, *src, val_types, errors)
                && ta != src_ty
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int cast src mismatch: expected `{src_ty}`, found `{ta}`"),
                });
            }
        }
        InstKind::Call { callee, args } => {
            if let Some(target_fn) = module.functions.get(callee.0 as usize) {
                if args.len() != target_fn.params.len() {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("call arity mismatch to `{}`", target_fn.name),
                    });
                }
                for (a, (_, pt)) in args.iter().zip(target_fn.params.iter()) {
                    if let Some(at) = require_val(func, *a, val_types, errors)
                        && at != pt
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "call argument type mismatch to `{}`: expected `{pt}`, found `{at}`",
                                target_fn.name
                            ),
                        });
                    }
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("call target FuncId({}) out of bounds", callee.0),
                });
            }
        }
        InstKind::ExternCall { callee, args } => {
            if let Some(ext_fn) = module.extern_functions.get(callee.0 as usize) {
                if args.len() != ext_fn.params.len() {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("extern call arity mismatch to `{}`", ext_fn.name),
                    });
                }
                for (a, (_, pt)) in args.iter().zip(ext_fn.params.iter()) {
                    if let Some(at) = require_val(func, *a, val_types, errors)
                        && at != pt
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "extern call argument type mismatch to `{}`: expected `{pt}`, found `{at}`",
                                ext_fn.name
                            ),
                        });
                    }
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("extern call target ExternFuncId({}) out of bounds", callee.0),
                });
            }
        }
        InstKind::BatchStart { calls, arg, len } => {
            require_val(func, *calls, val_types, errors);
            require_val(func, *arg, val_types, errors);
            require_val(func, *len, val_types, errors);
        }
        InstKind::BatchNext { batch, index } => {
            require_val(func, *batch, val_types, errors);
            require_val(func, *index, val_types, errors);
        }
        InstKind::BatchEnd(batch) => {
            require_val(func, *batch, val_types, errors);
        }
        InstKind::CallIndirect { callee, args } => {
            if let Some(IrType::Fn {
                params,
                return_type,
            }) = require_val(func, *callee, val_types, errors).cloned()
            {
                if args.len() != params.len() {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "call_indirect arity mismatch: expected {}, found {}",
                            params.len(),
                            args.len()
                        ),
                    });
                }
                for (a, pt) in args.iter().zip(params.iter()) {
                    if let Some(at) = require_val(func, *a, val_types, errors)
                        && at != pt
                    {
                        errors.push(IrVerifyError {
                            function: func.name.clone(),
                            message: format!(
                                "call_indirect argument mismatch: expected `{pt}`, found `{at}`"
                            ),
                        });
                    }
                }
                if *return_type != inst.ty {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!(
                            "call_indirect return mismatch: expected `{return_type}`, found `{}`",
                            inst.ty
                        ),
                    });
                }
            } else {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: "call_indirect target must have `fn(...)` type".to_string(),
                });
            }
        }
        InstKind::CancelTokenCancel(tok) | InstKind::CancelTokenIsCancelled(tok) => {
            if let Some(tt) = require_val(func, *tok, val_types, errors)
                && *tt != IrType::CancelToken
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("cancel_token op expected `cancel_token`, found `{tt}`"),
                });
            }
        }
        InstKind::ErrorFromCode(v) => {
            if let Some(vt) = require_val(func, *v, val_types, errors)
                && *vt != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("error_from_code expected `i64`, found `{vt}`"),
                });
            }
        }
        InstKind::ErrorCode(v) => {
            if let Some(vt) = require_val(func, *v, val_types, errors)
                && *vt != IrType::Error
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("error_code expected `err`, found `{vt}`"),
                });
            }
        }
        InstKind::FsReadBytes(p) | InstKind::FsExists(p) | InstKind::EnvVar(p) | InstKind::IoEprintStr(p) => {
            if let Some(pt) = require_val(func, *p, val_types, errors)
                && *pt != IrType::String
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("os/io op expected `str`, found `{pt}`"),
                });
            }
        }
        InstKind::Sys { args, .. } => {
            for a in args {
                require_val(func, *a, val_types, errors);
            }
        }
        InstKind::FsWriteBytes { path, data } => {
            if let Some(pt) = require_val(func, *path, val_types, errors)
                && *pt != IrType::String
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("fs_write_bytes path must be `str`, found `{pt}`"),
                });
            }
            if let Some(dt) = require_val(func, *data, val_types, errors)
                && *dt != IrType::Slice(Box::new(IrType::U8))
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("fs_write_bytes data must be `slice<u8>`, found `{dt}`"),
                });
            }
        }
        InstKind::ProcessExit(code) => {
            if let Some(ct) = require_val(func, *code, val_types, errors)
                && *ct != IrType::I32
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("process_exit code must be `i32`, found `{ct}`"),
                });
            }
        }
        InstKind::CryptoRandomBytes(len) => {
            if let Some(lt) = require_val(func, *len, val_types, errors)
                && *lt != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("crypto_random_bytes len must be `i64`, found `{lt}`"),
                });
            }
        }
        InstKind::PtrIsNull(p) | InstKind::PtrCastConst(p) | InstKind::PtrRead(p) => {
            if let Some(pt) = require_val(func, *p, val_types, errors)
                && !matches!(pt, IrType::RawPtr { .. })
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("raw pointer op expected `*const/*mut`, found `{pt}`"),
                });
            }
        }
        InstKind::PtrOffset { ptr, delta } => {
            if let Some(pt) = require_val(func, *ptr, val_types, errors)
                && !matches!(pt, IrType::RawPtr { .. })
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("ptr_offset expected raw pointer, found `{pt}`"),
                });
            }
            if let Some(dt) = require_val(func, *delta, val_types, errors)
                && *dt != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("ptr_offset delta must be `i64`, found `{dt}`"),
                });
            }
        }
        InstKind::PtrWrite { ptr, value } => {
            if let Some(pt) = require_val(func, *ptr, val_types, errors) {
                match pt {
                    IrType::RawPtr {
                        mutable: true,
                        inner,
                    } => {
                        if let Some(vt) = require_val(func, *value, val_types, errors)
                            && vt != inner.as_ref()
                        {
                            errors.push(IrVerifyError {
                                function: func.name.clone(),
                                message: format!("ptr_write mismatch: expected `{inner}`, found `{vt}`"),
                            });
                        }
                    }
                    other => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("ptr_write expected `*mut _`, found `{other}`"),
                    }),
                }
            }
        }
        InstKind::ArenaNew(cap) => {
            if let Some(ct) = require_val(func, *cap, val_types, errors)
                && *ct != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("arena_new cap must be `i64`, found `{ct}`"),
                });
            }
        }
        InstKind::ArenaCap(a) | InstKind::ArenaUsed(a) | InstKind::ArenaReset { arena: a, .. } => {
            if let Some(at) = require_val(func, *a, val_types, errors) {
                let deref = match at {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Arena) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("arena op expected `arena`, found `{at}`"),
                    });
                }
            }
        }
        InstKind::ArenaAllocBytes { arena, size, align }
        | InstKind::ArenaAllocRaw { arena, size, align } => {
            if let Some(at) = require_val(func, *arena, val_types, errors) {
                let deref = match at {
                    IrType::Ref { inner, .. } => inner.as_ref(),
                    other => other,
                };
                if !matches!(deref, IrType::Arena) {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("arena alloc expected `arena`, found `{at}`"),
                    });
                }
            }
            for (lbl, v) in [("size", size), ("align", align)] {
                if let Some(t) = require_val(func, *v, val_types, errors)
                    && *t != IrType::I64
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("arena alloc {lbl} must be `i64`, found `{t}`"),
                    });
                }
            }
        }
        InstKind::CryptoZeroize(buf) => {
            if let Some(bt) = require_val(func, *buf, val_types, errors)
                && *bt != IrType::MutSlice(Box::new(IrType::U8))
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("crypto_zeroize expected `mut_slice<u8>`, found `{bt}`"),
                });
            }
        }
        InstKind::CryptoCtEq { a, b } => {
            for (lbl, v) in [("a", a), ("b", b)] {
                if let Some(t) = require_val(func, *v, val_types, errors)
                    && *t != IrType::Slice(Box::new(IrType::U8))
                {
                    errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("crypto_ct_eq {lbl} must be `slice<u8>`, found `{t}`"),
                    });
                }
            }
        }
        InstKind::CryptoCtSelect { choice, a, b } => {
            if let Some(ct) = require_val(func, *choice, val_types, errors)
                && *ct != IrType::Bool
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("crypto_ct_select choice must be `bool`, found `{ct}`"),
                });
            }
            if let Some(at) = require_val(func, *a, val_types, errors)
                && *at != inst.ty
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("crypto_ct_select a mismatch: expected `{}`, found `{at}`", inst.ty),
                });
            }
            if let Some(bt) = require_val(func, *b, val_types, errors)
                && *bt != inst.ty
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("crypto_ct_select b mismatch: expected `{}`, found `{bt}`", inst.ty),
                });
            }
        }
        InstKind::Assert { cond, .. } => {
            if let Some(ct) = require_val(func, *cond, val_types, errors)
                && *ct != IrType::Bool
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("assert condition must be `bool`, found `{ct}`"),
                });
            }
        }
        _ => {}
    }
}

impl fmt::Display for IrModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "; VELO IR v{}.{}.{} module `{}`",
            self.ir_version.0, self.ir_version.1, self.ir_version.2, self.name
        )?;
        for (i, s) in self.strings.iter().enumerate() {
            writeln!(f, "str @{i} = {s:?}")?;
        }
        for s in &self.structs {
            write!(f, "struct #{} {} {{ ", s.id.0, s.name)?;
            for (i, (fname, fty)) in s.fields.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{fname}: {fty}")?;
            }
            writeln!(f, " }}")?;
        }
        for e in &self.enums {
            write!(f, "enum #{} {} {{ ", e.id.0, e.name)?;
            for (i, v) in e.variants.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{}", v.name)?;
                if !v.fields.is_empty() {
                    write!(f, "(")?;
                    for (j, ft) in v.fields.iter().enumerate() {
                        if j > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{ft}")?;
                    }
                    write!(f, ")")?;
                }
            }
            writeln!(f, " }}")?;
        }
        for ext in &self.extern_functions {
            write!(f, "extern \"{}\" fn @{}(", ext.abi, ext.link_name)?;
            for (i, (pn, pt)) in ext.params.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{pn}: {pt}")?;
            }
            writeln!(f, ") -> {}", ext.return_type)?;
        }
        for func in &self.functions {
            if let Some(abi) = &func.extern_abi {
                write!(f, "extern \"{abi}\" ")?;
            }
            write!(f, "fn @{}(", func.name)?;
            for (i, (pn, pt)) in func.params.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{pn}: {pt}")?;
            }
            write!(f, ") -> {}", func.return_type)?;
            if !func.effects.is_empty() {
                write!(f, " effects [{}]", func.effects.join(", "))?;
            }
            writeln!(f, " {{")?;
            for bb in &func.blocks {
                writeln!(f, "  bb{}:", bb.id.0)?;
                for inst in &bb.instructions {
                    writeln!(f, "    v{}: {} = {:?}", inst.result.0, inst.ty, inst.kind)?;
                }
                if let Some(t) = &bb.terminator {
                    writeln!(f, "    {t:?}")?;
                }
            }
            writeln!(f, "}}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_diagnostics::DiagnosticBag;
    use velo_lexer::lex;
    use velo_parser::parse;
    use velo_resolve::resolve_program;
    use velo_semantic::check_program;
    use velo_span::FileId;

    #[test]
    fn lowers_and_verifies_decimal_program() {
        let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = 0.1
    let b = 0.2
    let c = a + b
    assert(c == 0.3)
    return Ok(())
}
"#;
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        let res = resolve_program(&prog, &mut diags);
        let checked = check_program(&prog, &res, &mut diags);
        assert!(!diags.has_errors());
        let ir = lower_program("test", &prog, &res, &checked);
        assert!(verify_module(&ir).is_ok());
    }

    #[test]
    fn verifier_rejects_malformed_ir_missing_terminator_and_float_in_dec_add() {
        let bad_mod = IrModule {
            ir_version: VELO_IR_VERSION,
            name: "bad".into(),
            strings: vec![],
            structs: vec![],
            enums: vec![],
            extern_functions: vec![],
            entry: Some(FuncId(0)),
            functions: vec![IrFunction {
                id: FuncId(0),
                is_pub: false,
                extern_abi: None,
                link_name: None,
                name: "main".into(),
                params: vec![],
                return_type: IrType::Unit,
                effects: vec![],
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    instructions: vec![
                        Instruction {
                            result: ValueId(0),
                            ty: IrType::F64,
                            kind: InstKind::ConstFloat64(0),
                            span: Span::DUMMY,
                        },
                        Instruction {
                            result: ValueId(1),
                            ty: IrType::Decimal,
                            kind: InstKind::DecAdd(ValueId(0), ValueId(0)),
                            span: Span::DUMMY,
                        },
                    ],
                    terminator: None,
                }],
            }],
        };
        let errs = verify_module(&bad_mod).unwrap_err();
        assert!(errs.len() >= 2);
    }
}
