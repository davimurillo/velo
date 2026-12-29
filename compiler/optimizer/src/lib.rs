//! Exact-semantics IR optimizer for VELO (VELO-SPEC-005).
//!
//! Uses `velo-rt-decimal` directly so compile-time constant folding is guaranteed
//! mathematically identical to runtime evaluation (zero floating-point approximation).

use std::collections::HashMap;
use velo_ir::{CmpOp, InstKind, IrFunction, IrModule, ValueId};
use velo_rt_decimal::Decimal;

/// Optimization level controlling IR transformation passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptLevel {
    /// No IR optimization passes (preserves every runtime computation verbatim).
    O0,
    /// Exact constant folding for pure integer and decimal operations (never hides overflows).
    O1,
}

/// Runs exact-semantics optimization passes on a verified [`IrModule`].
pub fn optimize_module(module: &mut IrModule, level: OptLevel) {
    if level == OptLevel::O0 {
        return;
    }
    for func in &mut module.functions {
        fold_constants(func);
    }
}

fn fold_constants(func: &mut IrFunction) {
    let mut const_ints: HashMap<ValueId, (velo_ir::IrType, i64)> = HashMap::new();
    let mut const_decs: HashMap<ValueId, Decimal> = HashMap::new();
    let mut const_bools: HashMap<ValueId, bool> = HashMap::new();

    for bb in &mut func.blocks {
        for inst in &mut bb.instructions {
            match &inst.kind {
                InstKind::ConstInt(v) => {
                    const_ints.insert(inst.result, (inst.ty.clone(), *v));
                }
                InstKind::ConstDecimal(d) => {
                    const_decs.insert(inst.result, *d);
                }
                InstKind::ConstBool(b) => {
                    const_bools.insert(inst.result, *b);
                }
                InstKind::IntAdd(a, b) => {
                    if let (Some((ta, x)), Some((tb, y))) = (const_ints.get(a), const_ints.get(b))
                        && *ta == velo_ir::IrType::I64
                        && *tb == velo_ir::IrType::I64
                        && let Some(sum) = x.checked_add(*y)
                    {
                        inst.kind = InstKind::ConstInt(sum);
                        const_ints.insert(inst.result, (velo_ir::IrType::I64, sum));
                    }
                }
                InstKind::IntSub(a, b) => {
                    if let (Some((ta, x)), Some((tb, y))) = (const_ints.get(a), const_ints.get(b))
                        && *ta == velo_ir::IrType::I64
                        && *tb == velo_ir::IrType::I64
                        && let Some(diff) = x.checked_sub(*y)
                    {
                        inst.kind = InstKind::ConstInt(diff);
                        const_ints.insert(inst.result, (velo_ir::IrType::I64, diff));
                    }
                }
                InstKind::IntMul(a, b) => {
                    if let (Some((ta, x)), Some((tb, y))) = (const_ints.get(a), const_ints.get(b))
                        && *ta == velo_ir::IrType::I64
                        && *tb == velo_ir::IrType::I64
                        && let Some(prod) = x.checked_mul(*y)
                    {
                        inst.kind = InstKind::ConstInt(prod);
                        const_ints.insert(inst.result, (velo_ir::IrType::I64, prod));
                    }
                }
                InstKind::DecAdd(a, b) => {
                    if let (Some(&x), Some(&y)) = (const_decs.get(a), const_decs.get(b))
                        && let Ok(sum) = x.checked_add(y)
                    {
                        inst.kind = InstKind::ConstDecimal(sum);
                        const_decs.insert(inst.result, sum);
                    }
                }
                InstKind::DecSub(a, b) => {
                    if let (Some(&x), Some(&y)) = (const_decs.get(a), const_decs.get(b))
                        && let Ok(diff) = x.checked_sub(y)
                    {
                        inst.kind = InstKind::ConstDecimal(diff);
                        const_decs.insert(inst.result, diff);
                    }
                }
                InstKind::DecMul(a, b) => {
                    if let (Some(&x), Some(&y)) = (const_decs.get(a), const_decs.get(b))
                        && let Ok(prod) = x.checked_mul(y)
                    {
                        inst.kind = InstKind::ConstDecimal(prod);
                        const_decs.insert(inst.result, prod);
                    }
                }
                InstKind::DecNeg(a) => {
                    if let Some(&x) = const_decs.get(a) {
                        let neg = x.neg();
                        inst.kind = InstKind::ConstDecimal(neg);
                        const_decs.insert(inst.result, neg);
                    }
                }
                InstKind::DecCmp(op, a, b) => {
                    if let (Some(&x), Some(&y)) = (const_decs.get(a), const_decs.get(b)) {
                        let res = match op {
                            CmpOp::Eq => x == y,
                            CmpOp::Ne => x != y,
                            CmpOp::Lt => x < y,
                            CmpOp::Le => x <= y,
                            CmpOp::Gt => x > y,
                            CmpOp::Ge => x >= y,
                        };
                        inst.kind = InstKind::ConstBool(res);
                        const_bools.insert(inst.result, res);
                    }
                }
                InstKind::BoolNot(a) => {
                    if let Some(&x) = const_bools.get(a) {
                        inst.kind = InstKind::ConstBool(!x);
                        const_bools.insert(inst.result, !x);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_ir::{BasicBlock, BlockId, FuncId, Instruction, IrType, Terminator, VELO_IR_VERSION, verify_module};
    use velo_span::Span;

    #[test]
    fn folds_exact_decimal_addition_without_float_error() {
        let mut m = IrModule {
            ir_version: VELO_IR_VERSION,
            name: "fold".into(),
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
                return_type: IrType::Decimal,
                effects: vec![],
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    instructions: vec![
                        Instruction {
                            result: ValueId(0),
                            ty: IrType::Decimal,
                            kind: InstKind::ConstDecimal(Decimal::parse_str("0.1").unwrap()),
                            span: Span::DUMMY,
                        },
                        Instruction {
                            result: ValueId(1),
                            ty: IrType::Decimal,
                            kind: InstKind::ConstDecimal(Decimal::parse_str("0.2").unwrap()),
                            span: Span::DUMMY,
                        },
                        Instruction {
                            result: ValueId(2),
                            ty: IrType::Decimal,
                            kind: InstKind::DecAdd(ValueId(0), ValueId(1)),
                            span: Span::DUMMY,
                        },
                    ],
                    terminator: Some(Terminator::Return(ValueId(2))),
                }],
            }],
        };

        optimize_module(&mut m, OptLevel::O1);
        assert!(verify_module(&m).is_ok());
        match m.functions[0].blocks[0].instructions[2].kind {
            InstKind::ConstDecimal(d) => assert_eq!(d, Decimal::parse_str("0.3").unwrap()),
            ref other => panic!("expected folded ConstDecimal(0.3), got {other:?}"),
        }
    }
}
