//! Abstract Syntax Tree definitions for VELO (VELO-SPEC-002).

use velo_span::Span;

/// Unique node identifier within a parsed compilation unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

/// Identifier with exact source span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// Hierarchical effect path such as `io.stdout` or `fs.read`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectPath {
    pub segments: Vec<String>,
    pub span: Span,
}

impl EffectPath {
    pub fn display_path(&self) -> String {
        self.segments.join(".")
    }
}

/// Top-level parsed compilation unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub items: Vec<Item>,
}

/// Generic type parameter with optional `+`-separated trait bounds (`T: Summary + Clone`, VELO-SPEC-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeParam {
    pub name: Ident,
    pub bounds: Vec<Ident>,
    pub span: Span,
}

/// Top-level item declarations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Import(ImportDecl),
    Function(FunctionDecl),
    ExternBlock(ExternBlockDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    Impl(ImplDecl),
    Const(ConstDecl),
    TypeAlias(TypeAliasDecl),
}

/// Nominal trait declaration (`trait Summary { fn summarize(&self) -> String }`, VELO-SPEC-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraitDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

/// Required method signature inside a `trait` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraitMethodSig {
    pub id: NodeId,
    pub name: Ident,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub effects: Vec<EffectPath>,
    pub span: Span,
}

/// Foreign ABI declaration block (`extern "C" { fn foo(x: Int64) -> Int64 }`, VELO-SPEC-014).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternBlockDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub abi: String,
    pub abi_span: Span,
    pub functions: Vec<ExternFnDecl>,
    pub span: Span,
}

/// Single foreign function signature inside an `extern "C" { ... }` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternFnDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Ident,
    /// Original unmangled foreign symbol name across multi-file linking.
    pub link_name: Option<String>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub span: Span,
}

/// Module import declaration (`import std::finance { compute_tax }` or `import billing::tax as tx`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportDecl {
    pub id: NodeId,
    pub path: Vec<Ident>,
    pub spec: ImportSpec,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSpec {
    /// Imports module namespace (`import a::b` or `import a::b as alias`).
    Module { alias: Option<Ident> },
    /// Imports explicit `pub` symbols into local scope (`import a::b { Foo, bar }`).
    Symbols(Vec<Ident>),
}

/// Inherent (`impl Type`) or trait (`impl Trait for Type`) block, with optional generic parameters (VELO-SPEC-010, VELO-SPEC-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplDecl {
    pub id: NodeId,
    pub type_params: Vec<TypeParam>,
    pub trait_name: Option<Ident>,
    pub target: Ident,
    pub target_type_args: Vec<TypeArg>,
    pub methods: Vec<FunctionDecl>,
    pub span: Span,
}

/// Method receiver modifier for `self`, `&self`, or `&mut self` (VELO-SPEC-010).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiverKind {
    None,
    Value,
    Ref,
    RefMut,
}

/// Function declaration including optional explicit `effects [...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionDecl {
    pub id: NodeId,
    pub is_pub: bool,
    /// Optional foreign ABI export (`extern "C" fn ...`, VELO-SPEC-014).
    pub extern_abi: Option<(String, Span)>,
    /// Original unmangled C-ABI link name preserved across multi-file module linking.
    pub link_name: Option<String>,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub effects: Vec<EffectPath>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub id: NodeId,
    pub name: Ident,
    pub ty: TypeExpr,
    pub receiver: ReceiverKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub is_repr_c: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub fields: Vec<FieldDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDecl {
    pub is_pub: bool,
    pub name: Ident,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub variants: Vec<VariantDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDecl {
    pub name: Ident,
    pub fields: Vec<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Ident,
    pub ty: TypeExpr,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeAliasDecl {
    pub id: NodeId,
    pub is_pub: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub target: TypeExpr,
    pub span: Span,
}

/// Type expression AST node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeExpr {
    pub id: NodeId,
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeExprKind {
    Named {
        path: Vec<Ident>,
        args: Vec<TypeArg>,
    },
    Reference {
        mutable: bool,
        inner: Box<TypeExpr>,
    },
    Slice(Box<TypeExpr>),
    MutSlice(Box<TypeExpr>),
    RawPtr {
        mutable: bool,
        inner: Box<TypeExpr>,
    },
    Fn {
        params: Vec<TypeExpr>,
        return_type: Box<TypeExpr>,
    },
    Tuple(Vec<TypeExpr>),
}

/// Closure parameter with optional explicit type annotation (`|x|` or `|x: Decimal|`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureParam {
    pub id: NodeId,
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

/// Generic argument supporting both types (`Money<USD>`) and integer parameters (`Decimal<18, 2>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeArg {
    Type(TypeExpr),
    IntConst(u64, Span),
}

/// Lexically scoped block of statements with an optional tail expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub id: NodeId,
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

/// Statements inside a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub id: NodeId,
    pub kind: StmtKind,
    pub span: Span,
}

/// Single field/tuple-index projection step in an assignment target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldStep {
    Named(Ident),
    Index(usize, Span),
}

/// Assignment destination: bare variable, field/tuple path, or bounds-checked index `v[i]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignTarget {
    Var(Ident),
    Field {
        root: Ident,
        steps: Vec<FieldStep>,
    },
    Index {
        root: Ident,
        index: Box<Expr>,
    },
}

impl AssignTarget {
    pub fn root_ident(&self) -> &Ident {
        match self {
            Self::Var(id) => id,
            Self::Field { root, .. } | Self::Index { root, .. } => root,
        }
    }
}

/// Iterable source for a `for x in ...` loop (VELO-SPEC-013).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForIter {
    Range { start: Expr, end: Expr },
    Collection(Expr),
}

/// Named field initializer inside a struct literal (`Point { x: 1, y }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructFieldInit {
    pub name: Ident,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StmtKind {
    Let {
        mutable: bool,
        name: Option<Ident>, // `None` for wildcard `_`
        ty: Option<TypeExpr>,
        init: Expr,
    },
    Assign {
        target: AssignTarget,
        value: Expr,
    },
    Return(Option<Expr>),
    Discard(Expr),
    Assert {
        cond: Expr,
        message: Option<Expr>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    For {
        var: Ident,
        iter: ForIter,
        body: Block,
    },
    Break,
    Continue,
    Expr(Expr),
}

/// Expressions evaluated strictly left-to-right (VELO-SPEC-003).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    pub id: NodeId,
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    Unit,
    Bool(bool),
    Int {
        raw: String,
        radix: u32,
        suffix: Option<IntLitSuffix>,
    },
    Decimal(String),
    Float32(String),
    Float64(String),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntLitSuffix {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
    Ref,
    RefMut,
    Deref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// Single arm inside a `match` expression (`pattern => body`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    pub id: NodeId,
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

/// Pattern in a `match` arm (VELO-SPEC-011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub id: NodeId,
    pub kind: PatternKind,
    pub span: Span,
}

/// Pattern variable binding or wildcard `_`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternBinding {
    pub id: NodeId,
    pub name: Option<Ident>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternKind {
    Wildcard,
    Bool(bool),
    Int(i64),
    String(String),
    None,
    Some(PatternBinding),
    Ok(PatternBinding),
    Err(PatternBinding),
    Variant {
        module_alias: Option<Ident>,
        enum_name: Ident,
        variant: Ident,
        bindings: Vec<PatternBinding>,
    },
    Binding(PatternBinding),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprKind {
    Literal(Literal),
    Path {
        segments: Vec<Ident>,
        type_args: Vec<TypeArg>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: Ident,
        args: Vec<Expr>,
    },
    Field {
        receiver: Box<Expr>,
        field: Ident,
    },
    TupleIndex {
        receiver: Box<Expr>,
        index: usize,
        index_span: Span,
    },
    StructLiteral {
        name: Ident,
        type_args: Vec<TypeArg>,
        fields: Vec<StructFieldInit>,
    },
    Tuple(Vec<Expr>),
    ArrayLiteral(Vec<Expr>),
    Index {
        receiver: Box<Expr>,
        index: Box<Expr>,
    },
    Slice {
        receiver: Box<Expr>,
        start: Box<Expr>,
        end: Box<Expr>,
    },
    Closure {
        params: Vec<ClosureParam>,
        return_type: Option<TypeExpr>,
        body: Box<Expr>,
    },
    Cast {
        expr: Box<Expr>,
        target: TypeExpr,
    },
    Try(Box<Expr>),
    If {
        cond: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Block(Block),
    UnsafeBlock(Block),
    Error,
}
