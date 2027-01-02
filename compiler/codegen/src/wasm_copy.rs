//! Copies the WASM backend can skip (VELO-SPEC-046).
//!
//! `unwrap()` and `?` copy a `Copy` payload because the `Result` keeps it. When the `Result` is
//! the unnamed value a call just built, and nothing else reads its payload, no one can tell.

use std::collections::{HashMap, HashSet};
use velo_ir::{FuncId, InstKind, IrFunction, IrModule, Terminator, ValueId};

/// Functions whose every returned `Result` is built in the `return` from a payload of its own.
pub(crate) fn fresh_result_functions(ir: &IrModule) -> HashSet<FuncId> {
    ir.functions.iter().filter(|f| returns_fresh_results(f)).map(|f| f.id).collect()
}

fn returns_fresh_results(f: &IrFunction) -> bool {
    let insts = || f.blocks.iter().flat_map(|b| &b.instructions);
    let kinds: HashMap<ValueId, &InstKind> = insts().map(|i| (i.result, &i.kind)).collect();
    let mut uses: HashMap<ValueId, u32> = HashMap::new();
    for i in insts() {
        i.kind.for_each_operand(|v| *uses.entry(v).or_default() += 1);
    }
    f.blocks.iter().all(|b| match &b.terminator {
        Some(Terminator::Return(r)) => match kinds.get(r) {
            Some(InstKind::MakeErr(_)) => true,
            // Reading a local already copies it.
            Some(InstKind::MakeOk(v)) => {
                uses[v] == 1
                    && matches!(
                        kinds.get(v),
                        Some(InstKind::StructNew { .. } | InstKind::TupleNew(_) | InstKind::LocalGet(_))
                    )
            }
            _ => false,
        },
        _ => true,
    })
}

/// `Result` values of `f` whose payload can be taken without copying it.
pub(crate) fn owned_results(f: &IrFunction, fresh: &HashSet<FuncId>) -> HashSet<ValueId> {
    let mut owned = HashSet::new();
    let mut reads: HashMap<ValueId, u32> = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| &b.instructions) {
        match &i.kind {
            InstKind::Call { callee, .. } if fresh.contains(callee) => {
                owned.insert(i.result);
            }
            InstKind::ResultIsOk(_) | InstKind::ResultIsErr(_) | InstKind::ResultUnwrapErr(_) => continue,
            _ => {}
        }
        // Any use but one `ResultUnwrap` may keep the payload.
        let weight = if matches!(i.kind, InstKind::ResultUnwrap(_)) { 1 } else { 2 };
        i.kind.for_each_operand(|v| *reads.entry(v).or_default() += weight);
    }
    for b in &f.blocks {
        if let Some(Terminator::Return(v)) = &b.terminator {
            owned.remove(v);
        }
    }
    owned.retain(|v| reads.get(v).is_some_and(|n| *n == 1));
    owned
}
