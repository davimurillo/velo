//! Nominal static type system for VELO (VELO-SPEC-003, VELO-SPEC-004).

use std::fmt;
use velo_rt_decimal::MAX_PRECISION;

/// Fixed-width integer types (zero implicit conversions between any two widths/signedness).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::I8 => "Int8",
            Self::I16 => "Int16",
            Self::I32 => "Int32",
            Self::I64 => "Int64",
            Self::U8 => "UInt8",
            Self::U16 => "UInt16",
            Self::U32 => "UInt32",
            Self::U64 => "UInt64",
        }
    }

    pub const fn is_signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }

    pub const fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
        }
    }

    pub const fn byte_size(self) -> u32 {
        self.bits() / 8
    }

    pub const fn suffix_str(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
        }
    }

    pub fn from_suffix_str(s: &str) -> Option<Self> {
        match s {
            "i8" => Some(Self::I8),
            "i16" => Some(Self::I16),
            "i32" => Some(Self::I32),
            "i64" => Some(Self::I64),
            "u8" => Some(Self::U8),
            "u16" => Some(Self::U16),
            "u32" => Some(Self::U32),
            "u64" => Some(Self::U64),
            _ => None,
        }
    }

    pub fn from_type_name(s: &str) -> Option<Self> {
        match s {
            "Int8" => Some(Self::I8),
            "Int16" => Some(Self::I16),
            "Int32" => Some(Self::I32),
            "Int64" => Some(Self::I64),
            "UInt8" => Some(Self::U8),
            "UInt16" => Some(Self::U16),
            "UInt32" => Some(Self::U32),
            "UInt64" => Some(Self::U64),
            _ => None,
        }
    }

    pub const fn min_i128(self) -> i128 {
        match self {
            Self::I8 => i8::MIN as i128,
            Self::I16 => i16::MIN as i128,
            Self::I32 => i32::MIN as i128,
            Self::I64 => i64::MIN as i128,
            Self::U8 | Self::U16 | Self::U32 | Self::U64 => 0,
        }
    }

    pub const fn max_i128(self) -> i128 {
        match self {
            Self::I8 => i8::MAX as i128,
            Self::I16 => i16::MAX as i128,
            Self::I32 => i32::MAX as i128,
            Self::I64 => i64::MAX as i128,
            Self::U8 => u8::MAX as i128,
            Self::U16 => u16::MAX as i128,
            Self::U32 => u32::MAX as i128,
            Self::U64 => u64::MAX as i128,
        }
    }

    /// Returns `true` iff every value representable in `src` fits in `self` with zero loss.
    pub const fn can_widen_losslessly_from(self, src: Self) -> bool {
        src.min_i128() >= self.min_i128() && src.max_i128() <= self.max_i128()
    }

    pub const fn mask_u64(self) -> u64 {
        match self {
            Self::I8 | Self::U8 => 0xFF,
            Self::I16 | Self::U16 => 0xFFFF,
            Self::I32 | Self::U32 => 0xFFFF_FFFF,
            Self::I64 | Self::U64 => u64::MAX,
        }
    }

    pub const fn fits_i128(self, value: i128) -> bool {
        value >= self.min_i128() && value <= self.max_i128()
    }
}

/// Nominal currency identifier for `Money<C>` and `Rate<From, To>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CurrencySym(pub String);

/// Core VELO type representation (strictly nominal).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Unit,
    Never,
    Bool,
    String,
    Int(IntType),
    /// Exact 128-bit financial decimal (default for decimal literals).
    Decimal,
    /// Fixed precision/scale decimal (`Decimal<P, S>`, SQL DECIMAL / COBOL COMP-3).
    DecimalFixed {
        precision: u8,
        scale: u8,
    },
    BigDecimal,
    Float32,
    Float64,
    /// Statically currency-checked money (`Money<USD>`, `Money<EUR>`).
    Money(CurrencySym),
    DynamicMoney,
    Percentage,
    Rate {
        from: CurrencySym,
        to: CurrencySym,
    },
    RoundingMode,
    DecimalError,
    Error,
    Result(Box<Type>, Box<Type>),
    Option(Box<Type>),
    Vec(Box<Type>),
    Box(Box<Type>),
    HashMap(Box<Type>, Box<Type>),
    HashSet(Box<Type>),
    CancelToken,
    TaskGroup(Box<Type>),
    TaskReport(Box<Type>),
    Slice(Box<Type>),
    MutSlice(Box<Type>),
    RawPtr {
        mutable: bool,
        inner: Box<Type>,
    },
    Arena,
    Fn {
        params: Vec<Type>,
        return_type: Box<Type>,
    },
    Ref {
        mutable: bool,
        inner: Box<Type>,
    },
    Tuple(Vec<Type>),
    Struct(String),
    Enum(String),
    Named(String),
    /// Sentinel type used only after emitting a diagnostic to avoid error cascades.
    Poison,
}

impl Type {
    pub fn is_numeric_decimal(&self) -> bool {
        matches!(self, Self::Decimal | Self::DecimalFixed { .. } | Self::BigDecimal)
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Self::Float32 | Self::Float64)
    }

    pub fn is_int(&self) -> bool {
        matches!(self, Self::Int(_))
    }

    pub fn is_result(&self) -> bool {
        matches!(self, Self::Result(_, _))
    }

    pub fn is_poison(&self) -> bool {
        matches!(self, Self::Poison)
    }

    /// Validates `Decimal<P, S>` constraints (`1 <= P <= 38`, `0 <= S <= P`).
    pub fn validate_decimal_fixed(precision: u8, scale: u8) -> bool {
        (1..=MAX_PRECISION).contains(&precision) && scale <= precision
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("Unit"),
            Self::Never => f.write_str("Never"),
            Self::Bool => f.write_str("Bool"),
            Self::String => f.write_str("String"),
            Self::Int(it) => f.write_str(it.as_str()),
            Self::Decimal => f.write_str("Decimal"),
            Self::DecimalFixed { precision, scale } => write!(f, "Decimal<{precision}, {scale}>"),
            Self::BigDecimal => f.write_str("BigDecimal"),
            Self::Float32 => f.write_str("Float32"),
            Self::Float64 => f.write_str("Float64"),
            Self::Money(c) => write!(f, "Money<{}>", c.0),
            Self::DynamicMoney => f.write_str("DynamicMoney"),
            Self::Percentage => f.write_str("Percentage"),
            Self::Rate { from, to } => write!(f, "Rate<{}, {}>", from.0, to.0),
            Self::RoundingMode => f.write_str("RoundingMode"),
            Self::DecimalError => f.write_str("DecimalError"),
            Self::Error => f.write_str("Error"),
            Self::Result(ok, err) => write!(f, "Result<{ok}, {err}>"),
            Self::Option(inner) => write!(f, "Option<{inner}>"),
            Self::Vec(elem) => write!(f, "Vec<{elem}>"),
            Self::Box(inner) => write!(f, "Box<{inner}>"),
            Self::HashMap(k, v) => write!(f, "HashMap<{k}, {v}>"),
            Self::HashSet(elem) => write!(f, "HashSet<{elem}>"),
            Self::CancelToken => f.write_str("CancelToken"),
            Self::TaskGroup(t) => write!(f, "TaskGroup<{t}>"),
            Self::TaskReport(t) => write!(f, "TaskReport<{t}>"),
            Self::Slice(elem) => write!(f, "&[{elem}]"),
            Self::MutSlice(elem) => write!(f, "&mut [{elem}]"),
            Self::RawPtr {
                mutable: false,
                inner,
            } => write!(f, "*const {inner}"),
            Self::RawPtr {
                mutable: true,
                inner,
            } => write!(f, "*mut {inner}"),
            Self::Arena => f.write_str("Arena"),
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
                write!(f, ") -> {return_type}")
            }
            Self::Ref { mutable: true, inner } => write!(f, "&mut {inner}"),
            Self::Ref { mutable: false, inner } => write!(f, "&{inner}"),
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
            Self::Struct(n) | Self::Enum(n) | Self::Named(n) => f.write_str(n),
            Self::Poison => f.write_str("<error>"),
        }
    }
}

/// Function type signature registered during semantic analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnSignature {
    pub name: String,
    pub params: Vec<Type>,
    pub return_type: Type,
    pub effects: Vec<String>,
}

/// Nominal struct definition metadata (VELO-SPEC-010, VELO-SPEC-019).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructInfo {
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub is_repr_c: bool,
}

/// Variant definition inside a nominal `enum` (VELO-SPEC-011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumVariantInfo {
    pub name: String,
    pub fields: Vec<Type>,
}

/// Nominal algebraic enum definition metadata (VELO-SPEC-011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumInfo {
    pub name: String,
    pub variants: Vec<EnumVariantInfo>,
}

/// Receiver discipline for methods inside `impl TypeName` blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodReceiver {
    Static,
    Value,
    Ref,
    RefMut,
}

/// Method signature registered for a nominal type inside `impl` blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodSignature {
    pub canonical_name: String,
    pub receiver: MethodReceiver,
    /// Full parameter list (including `self` at index 0 for instance methods).
    pub params: Vec<Type>,
    pub return_type: Type,
    pub effects: Vec<String>,
}

/// Required method signature inside a nominal `trait` declaration (VELO-SPEC-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraitMethodInfo {
    pub name: String,
    pub receiver: MethodReceiver,
    /// Parameter types using `Type::Named("Self")` for the implementing type.
    pub params: Vec<Type>,
    pub return_type: Type,
    pub effects: Vec<String>,
}

/// Nominal trait definition metadata (VELO-SPEC-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraitInfo {
    pub name: String,
    pub methods: Vec<TraitMethodInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nominal_money_types_are_distinct() {
        let usd = Type::Money(CurrencySym("USD".into()));
        let eur = Type::Money(CurrencySym("EUR".into()));
        assert_ne!(usd, eur);
        assert_eq!(usd.to_string(), "Money<USD>");
    }

    #[test]
    fn fixed_decimal_precision_validation() {
        assert!(Type::validate_decimal_fixed(18, 2));
        assert!(Type::validate_decimal_fixed(38, 38));
        assert!(!Type::validate_decimal_fixed(0, 0));
        assert!(!Type::validate_decimal_fixed(39, 2));
        assert!(!Type::validate_decimal_fixed(5, 6));
    }
}
