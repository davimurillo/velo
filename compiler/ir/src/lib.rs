//! VELO Intermediate Representation (VELO IR v0.1), deterministic AST->IR lowering,
//! and mandatory invariant verifier (VELO-SPEC-005).

use std::collections::{HashMap, HashSet};
use std::fmt;
use velo_ast as ast;
use velo_resolve::{Resolution, SymbolId};
use velo_rt_abi::AbiStatus;
use velo_rt_decimal::{Decimal, RoundingMode};
use velo_semantic::CheckedProgram;
use velo_span::Span;
use velo_types::Type;

pub const VELO_IR_VERSION: (u16, u16, u16) = (0, 1, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FuncId(pub u32);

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
    I64,
    Decimal,
    DecimalFixed { precision: u8, scale: u8 },
    F64,
    String,
    Money(String),
    Rate { from: String, to: String },
    RoundingMode,
    DecimalError,
    Error,
    Result(Box<IrType>, Box<IrType>),
    Ref {
        mutable: bool,
        inner: Box<IrType>,
    },
}

impl IrType {
    pub fn from_velo_type(ty: &Type) -> Self {
        match ty {
            Type::Unit | Type::Never | Type::Poison => Self::Unit,
            Type::Bool => Self::Bool,
            Type::Int(_) => Self::I64,
            Type::Decimal | Type::BigDecimal | Type::Percentage => Self::Decimal,
            Type::DecimalFixed { precision, scale } => Self::DecimalFixed {
                precision: *precision,
                scale: *scale,
            },
            Type::Float32 | Type::Float64 => Self::F64,
            Type::String => Self::String,
            Type::Money(c) => Self::Money(c.0.clone()),
            Type::DynamicMoney => Self::Money("DYN".to_string()),
            Type::Rate { from, to } => Self::Rate {
                from: from.0.clone(),
                to: to.0.clone(),
            },
            Type::RoundingMode => Self::RoundingMode,
            Type::DecimalError => Self::DecimalError,
            Type::Error => Self::Error,
            Type::Result(ok, err) => Self::Result(
                Box::new(Self::from_velo_type(ok)),
                Box::new(Self::from_velo_type(err)),
            ),
            Type::Option(inner) => Self::Result(
                Box::new(Self::from_velo_type(inner)),
                Box::new(Self::Unit),
            ),
            Type::Ref { mutable, inner } => Self::Ref {
                mutable: *mutable,
                inner: Box::new(Self::from_velo_type(inner)),
            },
            Type::Tuple(_) | Type::Named(_) => Self::Unit,
        }
    }

    pub fn is_decimal_like(&self) -> bool {
        matches!(self, Self::Decimal | Self::DecimalFixed { .. })
    }

    /// Returns `true` if values of this type have Copy semantics (VELO-SPEC-008 §2).
    /// Non-Copy types (such as owned `String` and unique `&mut T`) move on transfer.
    pub fn is_copy(&self) -> bool {
        match self {
            Self::Unit
            | Self::Bool
            | Self::I64
            | Self::Decimal
            | Self::DecimalFixed { .. }
            | Self::F64
            | Self::Money(_)
            | Self::Rate { .. }
            | Self::RoundingMode
            | Self::DecimalError
            | Self::Error => true,
            Self::Ref { mutable, .. } => !mutable,
            Self::String => false,
            Self::Result(ok, err) => ok.is_copy() && err.is_copy(),
        }
    }
}

impl fmt::Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => f.write_str("unit"),
            Self::Bool => f.write_str("bool"),
            Self::I64 => f.write_str("i64"),
            Self::Decimal => f.write_str("dec128"),
            Self::DecimalFixed { precision, scale } => write!(f, "dec<{precision},{scale}>"),
            Self::F64 => f.write_str("f64"),
            Self::String => f.write_str("str"),
            Self::Money(c) => write!(f, "money<{c}>"),
            Self::Rate { from, to } => write!(f, "rate<{from},{to}>"),
            Self::RoundingMode => f.write_str("rounding_mode"),
            Self::DecimalError => f.write_str("dec_err"),
            Self::Error => f.write_str("err"),
            Self::Result(ok, err) => write!(f, "result<{ok}, {err}>"),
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
    pub functions: Vec<IrFunction>,
    pub entry: Option<FuncId>,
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
    pub name: String,
    pub params: Vec<(String, IrType)>,
    pub return_type: IrType,
    pub effects: Vec<String>,
    pub locals: Vec<IrLocal>,
    pub blocks: Vec<BasicBlock>,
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

    IntAdd(ValueId, ValueId),
    IntSub(ValueId, ValueId),
    IntMul(ValueId, ValueId),
    IntDiv(ValueId, ValueId),
    IntRem(ValueId, ValueId),
    IntNeg(ValueId),
    IntCmp(CmpOp, ValueId, ValueId),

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

    MakeOk(ValueId),
    MakeErr(ValueId),
    ResultIsOk(ValueId),
    ResultIsErr(ValueId),
    ResultUnwrap(ValueId),
    ResultUnwrapErr(ValueId),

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
    PrintStr(ValueId),
    PrintInt(ValueId),
    PrintDec(ValueId),
    PrintBool(ValueId),
    Assert {
        cond: ValueId,
        msg: Option<StringId>,
    },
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
    let mut module = IrModule {
        ir_version: VELO_IR_VERSION,
        name: module_name.into(),
        strings: Vec::new(),
        functions: Vec::new(),
        entry: None,
    };

    let mut fn_ids: HashMap<String, FuncId> = HashMap::new();
    for item in &program.items {
        if let ast::Item::Function(f) = item {
            let id = FuncId(fn_ids.len() as u32);
            fn_ids.insert(f.name.name.clone(), id);
            if f.name.name == "main" {
                module.entry = Some(id);
            }
        }
    }

    for item in &program.items {
        if let ast::Item::Function(f) = item {
            let func_id = fn_ids[&f.name.name];
            let sig = &checked.fn_signatures[&f.name.name];
            let ret_ty = IrType::from_velo_type(&sig.return_type);
            let mut builder = FnLowerer {
                module: &mut module,
                resolution,
                checked,
                fn_ids: &fn_ids,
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
                    let ir_ty = IrType::from_velo_type(ty);
                    let local_id = builder.alloc_local(p.name.name.clone(), ir_ty.clone(), false, true, p.span);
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
            module.functions.push(IrFunction {
                id: func_id,
                is_pub: f.is_pub,
                name: f.name.name.clone(),
                params,
                return_type: ret_ty,
                effects: sig.effects.clone(),
                locals,
                blocks,
            });
        }
    }

    module
}

struct FnLowerer<'a> {
    module: &'a mut IrModule,
    resolution: &'a Resolution,
    checked: &'a CheckedProgram,
    fn_ids: &'a HashMap<String, FuncId>,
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
            .map(IrType::from_velo_type)
            .unwrap_or(IrType::Unit)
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
                        .map(IrType::from_velo_type)
                        .unwrap_or_else(|| self.expr_ir_type(init.id));
                    let local_id = self.alloc_local(ident.name.clone(), ty, *mutable, false, ident.span);
                    self.sym_to_local.insert(sym_id, local_id);
                    self.emit(IrType::Unit, InstKind::LocalSet(local_id, val), stmt.span);
                }
            }
            ast::StmtKind::Assign { value, .. } => {
                let val = self.lower_expr(value);
                if let Some(&sym_id) = self.resolution.node_symbols.get(&stmt.id)
                    && let Some(&local_id) = self.sym_to_local.get(&sym_id)
                {
                    self.emit(IrType::Unit, InstKind::LocalSet(local_id, val), stmt.span);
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
                    let v = i64::from_str_radix(raw, *radix).unwrap_or(0);
                    self.emit(IrType::I64, InstKind::ConstInt(v), expr.span)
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
                if let Some(&sym_id) = self.resolution.node_symbols.get(&expr.id)
                    && let Some(&local_id) = self.sym_to_local.get(&sym_id)
                {
                    let ty = self.locals[local_id.0 as usize].ty.clone();
                    return self.emit(ty, InstKind::LocalGet(local_id), expr.span);
                }
                self.emit(IrType::Unit, InstKind::ConstUnit, expr.span)
            }
            ast::ExprKind::Unary { op, operand } => {
                match op {
                    ast::UnaryOp::Ref | ast::UnaryOp::RefMut => {
                        let mutable = *op == ast::UnaryOp::RefMut;
                        if let Some(&sym_id) = self.resolution.node_symbols.get(&operand.id)
                            && let Some(&local) = self.sym_to_local.get(&sym_id)
                        {
                            return self.emit(
                                ir_ty,
                                InstKind::Borrow { local, mutable },
                                expr.span,
                            );
                        }
                        self.lower_expr(operand)
                    }
                    ast::UnaryOp::Neg => {
                        let v = self.lower_expr(operand);
                        let op_ty = self.expr_ir_type(operand.id);
                        if op_ty.is_decimal_like() {
                            self.emit(op_ty, InstKind::DecNeg(v), expr.span)
                        } else if op_ty == IrType::F64 {
                            self.emit(IrType::F64, InstKind::FloatNeg(v), expr.span)
                        } else {
                            self.emit(IrType::I64, InstKind::IntNeg(v), expr.span)
                        }
                    }
                    ast::UnaryOp::Not => {
                        let v = self.lower_expr(operand);
                        self.emit(IrType::Bool, InstKind::BoolNot(v), expr.span)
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

                // STRICT LEFT-TO-RIGHT EVALUATION (VELO-SPEC-003)
                let lv = self.lower_expr(lhs);
                let rv = self.lower_expr(rhs);
                let op_ty = self.expr_ir_type(lhs.id);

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

                // Integers
                match op {
                    ast::BinaryOp::Add => self.emit(IrType::I64, InstKind::IntAdd(lv, rv), expr.span),
                    ast::BinaryOp::Sub => self.emit(IrType::I64, InstKind::IntSub(lv, rv), expr.span),
                    ast::BinaryOp::Mul => self.emit(IrType::I64, InstKind::IntMul(lv, rv), expr.span),
                    ast::BinaryOp::Div => self.emit(IrType::I64, InstKind::IntDiv(lv, rv), expr.span),
                    ast::BinaryOp::Rem => self.emit(IrType::I64, InstKind::IntRem(lv, rv), expr.span),
                    _ => {
                        let cmp = map_cmp(*op).unwrap_or(CmpOp::Eq);
                        self.emit(IrType::Bool, InstKind::IntCmp(cmp, lv, rv), expr.span)
                    }
                }
            }
            ast::ExprKind::Call { callee, args } => {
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
                                    IrType::I64 => self.emit(IrType::Unit, InstKind::PrintInt(v), expr.span),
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
                            "Ok" => {
                                return self.emit(ir_ty, InstKind::MakeOk(arg_vals[0]), expr.span);
                            }
                            "Err" => {
                                return self.emit(ir_ty, InstKind::MakeErr(arg_vals[0]), expr.span);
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
                            _ => {}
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
                // Strictly left-to-right: receiver first, then args left-to-right
                let recv_v = self.lower_expr(receiver);
                let arg_vals: Vec<ValueId> = args.iter().map(|a| self.lower_expr(a)).collect();
                match method.name.as_str() {
                    "discard" => self.emit(IrType::Unit, InstKind::ConstUnit, expr.span),
                    "is_ok" => self.emit(IrType::Bool, InstKind::ResultIsOk(recv_v), expr.span),
                    "is_err" => self.emit(IrType::Bool, InstKind::ResultIsErr(recv_v), expr.span),
                    "unwrap" => self.emit(ir_ty, InstKind::ResultUnwrap(recv_v), expr.span),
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
            ast::ExprKind::Block(b) => self.lower_block(b),
            ast::ExprKind::Field { receiver, .. } => self.lower_expr(receiver),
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
                let expected = IrType::Ref {
                    mutable: *mutable,
                    inner: Box::new(loc.ty.clone()),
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
        InstKind::ResultUnwrapErr(res) => {
            if let Some(rt) = require_val(func, *res, val_types, errors) {
                match rt {
                    IrType::Result(_, err) if **err == inst.ty => {}
                    other => errors.push(IrVerifyError {
                        function: func.name.clone(),
                        message: format!("result_unwrap_err received `{other}`, expected `result<_, {}>`", inst.ty),
                    }),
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
        | InstKind::IntCmp(_, a, b) => {
            if let Some(ta) = require_val(func, *a, val_types, errors)
                && *ta != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int instruction received `{ta}`, expected `i64`"),
                });
            }
            if let Some(tb) = require_val(func, *b, val_types, errors)
                && *tb != IrType::I64
            {
                errors.push(IrVerifyError {
                    function: func.name.clone(),
                    message: format!("int instruction received `{tb}`, expected `i64`"),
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
        for func in &self.functions {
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
            entry: Some(FuncId(0)),
            functions: vec![IrFunction {
                id: FuncId(0),
                is_pub: false,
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
