//! CFG-based Ownership and Borrowing Checker for VELO (VELO-SPEC-008, M4).
//!
//! Operates directly over verified VELO IR basic-block CFGs and enforces:
//! - `E0402`: Use-after-move and borrow-of-moved value (across branches and loops)
//! - `E0403`: Aliasing XOR Mutability (NLL liveness-based borrow exclusivity)
//! - `E0404`: Returning references to function-local variables (dangling references)

mod sharing;

use std::collections::{BTreeSet, HashMap, HashSet};
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_ir::{
    BlockId, InstKind, Instruction, IrFunction, IrModule, IrType, LocalId, Terminator, ValueId,
};
use velo_span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct BorrowId(u32);

#[derive(Debug, Clone)]
struct BorrowInfo {
    target: LocalId,
    mutable: bool,
    span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveState {
    Uninit,
    Owned,
    Moved(Span),
}

/// Equal apart from where each value was moved: with two moves inside a loop the position can
/// alternate between rounds forever.
fn same_states(a: &[MoveState], b: &[MoveState]) -> bool {
    a.iter().zip(b).all(|(x, y)| std::mem::discriminant(x) == std::mem::discriminant(y))
}

/// Runs ownership, move, borrow-exclusivity, and dangling-reference checks on all functions.
pub fn check_ownership(module: &IrModule, diags: &mut DiagnosticBag) {
    for func in &module.functions {
        check_function(module, func, diags);
    }
}

fn check_function(module: &IrModule, func: &IrFunction, diags: &mut DiagnosticBag) {
    if func.blocks.is_empty() {
        return;
    }

    // ------------------------------------------------------------------------
    // Phase A: Collect borrows and propagate borrow provenance across values/locals
    // ------------------------------------------------------------------------
    let mut borrows: Vec<BorrowInfo> = Vec::new();
    let mut inst_borrow_id: HashMap<(BlockId, usize), BorrowId> = HashMap::new();
    let mut val_borrows: HashMap<ValueId, BTreeSet<BorrowId>> = HashMap::new();
    let mut local_borrows: Vec<BTreeSet<BorrowId>> = vec![BTreeSet::new(); func.locals.len()];

    for bb in &func.blocks {
        for (idx, inst) in bb.instructions.iter().enumerate() {
            match inst.kind {
                InstKind::Borrow { local, mutable }
                | InstKind::BorrowField { local, mutable, .. } => {
                    let bid = BorrowId(borrows.len() as u32);
                    borrows.push(BorrowInfo {
                        target: local,
                        mutable,
                        span: inst.span,
                    });
                    inst_borrow_id.insert((bb.id, idx), bid);
                    val_borrows.entry(inst.result).or_default().insert(bid);
                }
                _ => {}
            }
        }
    }

    // Propagate borrow provenance to fixpoint (handles local aliases, branches, and Result wrappers)
    loop {
        let mut changed = false;
        for bb in &func.blocks {
            for inst in &bb.instructions {
                match &inst.kind {
                    InstKind::LocalSet(lid, val) => {
                        if let Some(src) = val_borrows.get(val).cloned() {
                            let dst = &mut local_borrows[lid.0 as usize];
                            let before = dst.len();
                            dst.extend(src);
                            if dst.len() != before {
                                changed = true;
                            }
                        }
                    }
                    InstKind::LocalGet(lid)
                    | InstKind::Borrow { local: lid, .. }
                    | InstKind::BorrowField { local: lid, .. } => {
                        let src = &local_borrows[lid.0 as usize];
                        if !src.is_empty() {
                            let dst = val_borrows.entry(inst.result).or_default();
                            let before = dst.len();
                            dst.extend(src.iter().copied());
                            if dst.len() != before {
                                changed = true;
                            }
                        }
                    }
                    InstKind::MakeOk(v)
                    | InstKind::MakeSome(v)
                    | InstKind::ResultUnwrap(v)
                    | InstKind::OptionUnwrap(v)
                    | InstKind::BoxAsRef(v)
                    | InstKind::VecElemRef { vec: v, .. }
                    | InstKind::SliceElemRef { slice: v, .. }
                    | InstKind::SliceAsImmut(v)
                    | InstKind::SliceFromVec { vec: v, .. }
                    | InstKind::SliceSub { slice: v, .. }
                    | InstKind::ArenaAllocBytes { arena: v, .. } => {
                        if let Some(src) = val_borrows.get(v).cloned() {
                            let dst = val_borrows.entry(inst.result).or_default();
                            let before = dst.len();
                            dst.extend(src);
                            if dst.len() != before {
                                changed = true;
                            }
                        }
                    }
                    InstKind::MakeErr(v) | InstKind::ResultUnwrapErr(v) => {
                        // Error payloads (e.g. `Error`, `DecimalError`) carry no borrows when returning
                        // early via `?` on `Result<&mut [UInt8], Error>`; only propagate if the Err
                        // value itself is a reference/slice type.
                        let carries_borrow = match &inst.ty {
                            IrType::Ref { .. } | IrType::Slice(_) | IrType::MutSlice(_) => true,
                            IrType::Result(_, err_ty) => matches!(
                                err_ty.as_ref(),
                                IrType::Ref { .. } | IrType::Slice(_) | IrType::MutSlice(_)
                            ),
                            _ => false,
                        };
                        if carries_borrow && let Some(src) = val_borrows.get(v).cloned() {
                            let dst = val_borrows.entry(inst.result).or_default();
                            let before = dst.len();
                            dst.extend(src);
                            if dst.len() != before {
                                changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Check E0404: Returning a reference whose provenance points to a local stack slot
    for bb in &func.blocks {
        if let Some(Terminator::Return(ret_val)) = &bb.terminator
            && let Some(origin_borrows) = val_borrows.get(ret_val)
        {
            for &bid in origin_borrows {
                let binfo = &borrows[bid.0 as usize];
                let local = &func.locals[binfo.target.0 as usize];
                if local.is_param
                    && matches!(
                        local.ty,
                        IrType::Ref { .. } | IrType::Slice(_) | IrType::MutSlice(_)
                    )
                {
                    continue;
                }
                let ret_span = bb
                    .instructions
                    .last()
                    .map(|i| i.span)
                    .unwrap_or(binfo.span);
                diags.push(
                    Diagnostic::error(
                        "E0404",
                        format!(
                            "cannot return reference to local variable `{}`: reference would dangle after `{}` returns",
                            local.name, func.name
                        ),
                        ret_span,
                    )
                    .with_label(binfo.span, format!("`{}` is borrowed here", local.name))
                    .with_label(local.span, format!("`{}` is owned by `{}` and dropped on return", local.name, func.name))
                    .with_help("return an owned value instead of a reference to a local variable"),
                );
            }
        }
    }

    // ------------------------------------------------------------------------
    // Phase B: Backward CFG Liveness (NLL) for SSA values and locals
    // ------------------------------------------------------------------------
    let n_blocks = func.blocks.len();
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
    for (idx, bb) in func.blocks.iter().enumerate() {
        match &bb.terminator {
            Some(Terminator::Jump(t)) => {
                let ti = t.0 as usize;
                succs[idx].push(ti);
                preds[ti].push(idx);
            }
            Some(Terminator::Branch {
                then_bb, else_bb, ..
            }) => {
                let ti = then_bb.0 as usize;
                let ei = else_bb.0 as usize;
                succs[idx].push(ti);
                preds[ti].push(idx);
                if ei != ti {
                    succs[idx].push(ei);
                    preds[ei].push(idx);
                }
            }
            _ => {}
        }
    }

    let mut live_vals_in: Vec<HashSet<ValueId>> = vec![HashSet::new(); n_blocks];
    let mut live_vals_out: Vec<HashSet<ValueId>> = vec![HashSet::new(); n_blocks];
    let mut live_locals_in: Vec<HashSet<LocalId>> = vec![HashSet::new(); n_blocks];
    let mut live_locals_out: Vec<HashSet<LocalId>> = vec![HashSet::new(); n_blocks];

    loop {
        let mut changed = false;
        for idx in (0..n_blocks).rev() {
            let mut out_v = HashSet::new();
            let mut out_l = HashSet::new();
            for &s in &succs[idx] {
                out_v.extend(live_vals_in[s].iter().copied());
                out_l.extend(live_locals_in[s].iter().copied());
            }

            let mut cur_v = out_v.clone();
            let mut cur_l = out_l.clone();
            let bb = &func.blocks[idx];

            if let Some(term) = &bb.terminator {
                match term {
                    Terminator::Return(v) => {
                        cur_v.insert(*v);
                    }
                    Terminator::Branch { cond, .. } => {
                        cur_v.insert(*cond);
                    }
                    Terminator::Jump(_) | Terminator::Trap(_) => {}
                }
            }

            for inst in bb.instructions.iter().rev() {
                cur_v.remove(&inst.result);
                if let InstKind::LocalSet(lid, _) = inst.kind {
                    cur_l.remove(&lid);
                }
                if let InstKind::LocalGet(lid)
                    | InstKind::FieldSet { local: lid, .. }
                    | InstKind::Borrow { local: lid, .. }
                    | InstKind::BorrowField { local: lid, .. } = inst.kind
                {
                    cur_l.insert(lid);
                }
                for used_v in inst_used_values(inst) {
                    cur_v.insert(used_v);
                }
            }

            if cur_v != live_vals_in[idx]
                || cur_l != live_locals_in[idx]
                || out_v != live_vals_out[idx]
                || out_l != live_locals_out[idx]
            {
                live_vals_in[idx] = cur_v;
                live_locals_in[idx] = cur_l;
                live_vals_out[idx] = out_v;
                live_locals_out[idx] = out_l;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Precompute per-instruction `live_after` snapshots (NLL points)
    let mut inst_live_after: Vec<Vec<(HashSet<ValueId>, HashSet<LocalId>)>> =
        Vec::with_capacity(n_blocks);
    for (idx, bb) in func.blocks.iter().enumerate() {
        let mut cur_v = live_vals_out[idx].clone();
        let mut cur_l = live_locals_out[idx].clone();
        if let Some(term) = &bb.terminator {
            match term {
                Terminator::Return(v) => {
                    cur_v.insert(*v);
                }
                Terminator::Branch { cond, .. } => {
                    cur_v.insert(*cond);
                }
                Terminator::Jump(_) | Terminator::Trap(_) => {}
            }
        }
        let mut per_inst = vec![(HashSet::new(), HashSet::new()); bb.instructions.len()];
        for (i, inst) in bb.instructions.iter().enumerate().rev() {
            per_inst[i] = (cur_v.clone(), cur_l.clone());
            cur_v.remove(&inst.result);
            if let InstKind::LocalSet(lid, _) = inst.kind {
                cur_l.remove(&lid);
            }
            if let InstKind::LocalGet(lid)
                | InstKind::FieldSet { local: lid, .. }
                | InstKind::Borrow { local: lid, .. }
                | InstKind::BorrowField { local: lid, .. } = inst.kind
            {
                cur_l.insert(lid);
            }
            for used_v in inst_used_values(inst) {
                cur_v.insert(used_v);
            }
        }
        inst_live_after.push(per_inst);
    }

    // ------------------------------------------------------------------------
    // Phase C: Forward CFG Move-State Fixpoint (handles branches & while loops)
    // ------------------------------------------------------------------------
    let mut reachable = vec![false; n_blocks];
    let mut stack = vec![0usize];
    reachable[0] = true;
    while let Some(b) = stack.pop() {
        for &s in &succs[b] {
            if !reachable[s] {
                reachable[s] = true;
                stack.push(s);
            }
        }
    }

    let init_states: Vec<MoveState> = func
        .locals
        .iter()
        .map(|l| {
            if l.is_param {
                MoveState::Owned
            } else {
                MoveState::Uninit
            }
        })
        .collect();

    let mut entry_states: Vec<Vec<MoveState>> = vec![vec![MoveState::Uninit; func.locals.len()]; n_blocks];
    let mut exit_states: Vec<Vec<MoveState>> = vec![vec![MoveState::Uninit; func.locals.len()]; n_blocks];
    entry_states[0] = init_states;

    loop {
        let mut changed = false;
        for idx in 0..n_blocks {
            if !reachable[idx] {
                continue;
            }
            if idx > 0 {
                let mut merged = vec![MoveState::Uninit; func.locals.len()];
                for l in 0..func.locals.len() {
                    let mut acc = MoveState::Uninit;
                    for &p in &preds[idx] {
                        if !reachable[p] {
                            continue;
                        }
                        acc = join_move_state(acc, exit_states[p][l]);
                    }
                    merged[l] = acc;
                }
                if !same_states(&merged, &entry_states[idx]) {
                    entry_states[idx] = merged;
                    changed = true;
                }
            }

            let mut state = entry_states[idx].clone();
            for inst in &func.blocks[idx].instructions {
                apply_move_transfer(module, func, inst, &mut state);
            }
            if !same_states(&state, &exit_states[idx]) {
                exit_states[idx] = state;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // ------------------------------------------------------------------------
    // Phase D: Single diagnostic pass using converged move states + NLL borrows
    // ------------------------------------------------------------------------
    for idx in 0..n_blocks {
        if !reachable[idx] {
            continue;
        }
        let bb = &func.blocks[idx];
        let mut state = entry_states[idx].clone();

        for (i, inst) in bb.instructions.iter().enumerate() {
            let (live_v_after, live_l_after) = &inst_live_after[idx][i];
            let my_bid = inst_borrow_id.get(&(bb.id, i)).copied();

            // Active borrows at this program point: any borrow reachable from values or locals
            // still live after this instruction (excluding the borrow being created right now,
            // and excluding the old value of a local being overwritten by LocalSet).
            let overwritten_local = match inst.kind {
                InstKind::LocalSet(lid, _) => Some(lid),
                _ => None,
            };
            let active_borrows = collect_active_borrows(
                live_v_after,
                live_l_after,
                &val_borrows,
                &local_borrows,
                inst.result,
                my_bid,
                overwritten_local,
            );

            match &inst.kind {
                InstKind::LocalGet(lid) => {
                    let lid = *lid;
                    let local = &func.locals[lid.0 as usize];
                    if !module.is_type_copy(&local.ty) {
                        if let MoveState::Moved(moved_at) = state[lid.0 as usize] {
                            diags.push(
                                Diagnostic::error(
                                    "E0402",
                                    format!("use of moved value `{}`", local.name),
                                    inst.span,
                                )
                                .with_label(moved_at, format!("value `{}` moved here", local.name))
                                .with_help(format!("borrow `{}` instead using `&{}`", local.name, local.name)),
                            );
                        } else if let Some(conflict) =
                            find_any_borrow(&active_borrows, &borrows, lid)
                        {
                            diags.push(
                                Diagnostic::error(
                                    "E0403",
                                    format!("cannot move out of `{}` because it is borrowed", local.name),
                                    inst.span,
                                )
                                .with_label(conflict.span, format!("borrow of `{}` occurs here", local.name)),
                            );
                        }
                    } else if let Some(conflict) = find_mut_borrow(&active_borrows, &borrows, lid) {
                        diags.push(
                            Diagnostic::error(
                                "E0403",
                                format!("cannot use `{}` because it was mutably borrowed", local.name),
                                inst.span,
                            )
                            .with_label(conflict.span, format!("mutable borrow of `{}` occurs here", local.name)),
                        );
                    }
                }
                InstKind::LocalSet(lid, _) => {
                    let lid = *lid;
                    let local = &func.locals[lid.0 as usize];
                    if let Some(conflict) = find_any_borrow(&active_borrows, &borrows, lid) {
                        diags.push(
                            Diagnostic::error(
                                "E0403",
                                format!("cannot assign to `{}` because it is borrowed", local.name),
                                inst.span,
                            )
                            .with_label(conflict.span, format!("borrow of `{}` occurs here", local.name)),
                        );
                    }
                }
                InstKind::FieldSet { local: lid, .. } => {
                    let lid = *lid;
                    let local = &func.locals[lid.0 as usize];
                    if !module.is_type_copy(&local.ty)
                        && let MoveState::Moved(moved_at) = state[lid.0 as usize]
                    {
                        diags.push(
                            Diagnostic::error(
                                "E0402",
                                format!("cannot mutate field of moved value `{}`", local.name),
                                inst.span,
                            )
                            .with_label(moved_at, format!("value `{}` moved here", local.name)),
                        );
                    }
                    if let Some(conflict) = find_any_borrow(&active_borrows, &borrows, lid) {
                        diags.push(
                            Diagnostic::error(
                                "E0403",
                                format!("cannot mutate field of `{}` because it is borrowed", local.name),
                                inst.span,
                            )
                            .with_label(conflict.span, format!("borrow of `{}` occurs here", local.name)),
                        );
                    }
                }
                InstKind::Borrow { local: lid, mutable }
                | InstKind::BorrowField {
                    local: lid,
                    mutable,
                    ..
                } => {
                    let lid = *lid;
                    let mutable = *mutable;
                    let local = &func.locals[lid.0 as usize];
                    if !module.is_type_copy(&local.ty)
                        && let MoveState::Moved(moved_at) = state[lid.0 as usize]
                    {
                        diags.push(
                            Diagnostic::error(
                                "E0402",
                                format!("borrow of moved value `{}`", local.name),
                                inst.span,
                            )
                            .with_label(moved_at, format!("value `{}` moved here", local.name)),
                        );
                    }
                    if mutable {
                        if let Some(conflict) = find_any_borrow(&active_borrows, &borrows, lid) {
                            let kind_str = if conflict.mutable {
                                "already mutably borrowed"
                            } else {
                                "already borrowed as immutable"
                            };
                            diags.push(
                                Diagnostic::error(
                                    "E0403",
                                    format!("cannot borrow `{}` as mutable because it is {kind_str}", local.name),
                                    inst.span,
                                )
                                .with_label(conflict.span, "conflicting borrow occurs here"),
                            );
                        }
                    } else if let Some(conflict) = find_mut_borrow(&active_borrows, &borrows, lid) {
                        diags.push(
                            Diagnostic::error(
                                "E0403",
                                format!("cannot borrow `{}` as immutable because it is also borrowed as mutable", local.name),
                                inst.span,
                            )
                            .with_label(conflict.span, "mutable borrow occurs here"),
                        );
                    }
                }
                _ => {}
            }

            apply_move_transfer(module, func, inst, &mut state);
        }
    }

    sharing::check(module, func, &inst_live_after, &reachable, &preds, diags);
}

fn join_move_state(a: MoveState, b: MoveState) -> MoveState {
    match (a, b) {
        (MoveState::Moved(s), _) | (_, MoveState::Moved(s)) => MoveState::Moved(s),
        (MoveState::Owned, _) | (_, MoveState::Owned) => MoveState::Owned,
        (MoveState::Uninit, MoveState::Uninit) => MoveState::Uninit,
    }
}

fn apply_move_transfer(
    module: &IrModule,
    func: &IrFunction,
    inst: &Instruction,
    state: &mut [MoveState],
) {
    match inst.kind {
        InstKind::LocalSet(lid, _) => {
            state[lid.0 as usize] = MoveState::Owned;
        }
        InstKind::LocalGet(lid)
            if !module.is_type_copy(&func.locals[lid.0 as usize].ty)
                && matches!(state[lid.0 as usize], MoveState::Owned) =>
        {
            state[lid.0 as usize] = MoveState::Moved(inst.span);
        }
        _ => {}
    }
}

fn collect_active_borrows(
    live_v_after: &HashSet<ValueId>,
    live_l_after: &HashSet<LocalId>,
    val_borrows: &HashMap<ValueId, BTreeSet<BorrowId>>,
    local_borrows: &[BTreeSet<BorrowId>],
    cur_result: ValueId,
    cur_bid: Option<BorrowId>,
    overwritten_local: Option<LocalId>,
) -> BTreeSet<BorrowId> {
    let mut active = BTreeSet::new();
    for &v in live_v_after {
        if v == cur_result {
            continue;
        }
        if let Some(bs) = val_borrows.get(&v) {
            for &bid in bs {
                if Some(bid) != cur_bid {
                    active.insert(bid);
                }
            }
        }
    }
    for &l in live_l_after {
        if Some(l) == overwritten_local {
            continue;
        }
        for &bid in &local_borrows[l.0 as usize] {
            if Some(bid) != cur_bid {
                active.insert(bid);
            }
        }
    }
    active
}

fn find_any_borrow<'a>(
    active: &BTreeSet<BorrowId>,
    borrows: &'a [BorrowInfo],
    target: LocalId,
) -> Option<&'a BorrowInfo> {
    active
        .iter()
        .map(|bid| &borrows[bid.0 as usize])
        .find(|b| b.target == target)
}

fn find_mut_borrow<'a>(
    active: &BTreeSet<BorrowId>,
    borrows: &'a [BorrowInfo],
    target: LocalId,
) -> Option<&'a BorrowInfo> {
    active
        .iter()
        .map(|bid| &borrows[bid.0 as usize])
        .find(|b| b.target == target && b.mutable)
}

fn inst_used_values(inst: &Instruction) -> Vec<ValueId> {
    match &inst.kind {
        InstKind::ConstUnit
        | InstKind::ConstBool(_)
        | InstKind::ConstInt(_)
        | InstKind::ConstDecimal(_)
        | InstKind::ConstFloat64(_)
        | InstKind::ConstString(_)
        | InstKind::ConstRoundingMode(_)
        | InstKind::ConstError(_)
        | InstKind::ParamGet(_)
        | InstKind::LocalGet(_)
        | InstKind::Borrow { .. }
        | InstKind::BorrowField { .. }
        | InstKind::MakeNone
        | InstKind::MapNew
        | InstKind::CancelTokenNew
        | InstKind::TaskEffectBarrier
        | InstKind::UnsafeEffectBarrier
        | InstKind::PtrNull
        | InstKind::IoReadLineBytes
        | InstKind::EnvArgs
        | InstKind::ClockNowMs => Vec::new(),

        InstKind::LocalSet(_, v)
        | InstKind::FieldGet { base: v, .. }
        | InstKind::FieldSet { value: v, .. }
        | InstKind::MakeSome(v)
        | InstKind::OptionIsSome(v)
        | InstKind::OptionUnwrap(v)
        | InstKind::EnumTag(v)
        | InstKind::EnumField { base: v, .. }
        | InstKind::StrLen(v)
        | InstKind::StrTrim(v)
        | InstKind::ToStr(v)
        | InstKind::StrToUpper(v)
        | InstKind::StrToLower(v)
        | InstKind::StrAsBytes(v)
        | InstKind::StrFromUtf8(v)
        | InstKind::DecParse(v)
        | InstKind::Int64Parse(v)
        | InstKind::VecLen(v)
        | InstKind::VecCopy(v)
        | InstKind::VecPop(v)
        | InstKind::MapLen(v)
        | InstKind::MapKeys(v)
        | InstKind::MapValues(v)
        | InstKind::CancelTokenCancel(v)
        | InstKind::CancelTokenIsCancelled(v)
        | InstKind::ErrorFromCode(v)
        | InstKind::ErrorCode(v)
        | InstKind::DynamicMoneyCurrency(v)
        | InstKind::DynamicMoneyAmount(v)
        | InstKind::IntNeg(v)
        | InstKind::IntBitNot(v)
        | InstKind::IntCast { src: v, .. }
        | InstKind::IntTryCast { src: v, .. }
        | InstKind::DecNeg(v)
        | InstKind::DecFromI64(v)
        | InstKind::FloatNeg(v)
        | InstKind::BoolNot(v)
        | InstKind::MakeOk(v)
        | InstKind::MakeErr(v)
        | InstKind::ResultIsOk(v)
        | InstKind::ResultIsErr(v)
        | InstKind::ResultUnwrap(v)
        | InstKind::ResultUnwrapErr(v)
        | InstKind::MakeMoney { amount: v, .. }
        | InstKind::MoneyAmount(v)
        | InstKind::MakeRate { factor: v, .. }
        | InstKind::PrintStr(v)
        | InstKind::PrintInt(v)
        | InstKind::PrintDec(v)
        | InstKind::PrintBool(v)
        | InstKind::FsReadBytes(v)
        | InstKind::FsExists(v)
        | InstKind::IoEprintStr(v)
        | InstKind::EnvVar(v)
        | InstKind::ProcessExit(v)
        | InstKind::CryptoRandomBytes(v)
        | InstKind::PtrOf(v)
        | InstKind::PtrIsNull(v)
        | InstKind::PtrCastConst(v)
        | InstKind::PtrRead(v)
        | InstKind::ArenaNew(v)
        | InstKind::ArenaCap(v)
        | InstKind::ArenaUsed(v)
        | InstKind::ArenaReset { arena: v, .. }
        | InstKind::CryptoZeroize(v)
        | InstKind::Deref(v)
        | InstKind::BoxNew(v)
        | InstKind::BoxGet(v)
        | InstKind::BoxAsRef(v)
        | InstKind::SliceAsImmut(v)
        | InstKind::SliceLen(v)
        | InstKind::ClosureEnvGet { env: v, .. }
        | InstKind::Assert { cond: v, .. } => vec![*v],

        InstKind::IntAdd(a, b)
        | InstKind::IntSub(a, b)
        | InstKind::IntMul(a, b)
        | InstKind::IntDiv(a, b)
        | InstKind::IntRem(a, b)
        | InstKind::IntBitAnd(a, b)
        | InstKind::IntBitOr(a, b)
        | InstKind::IntBitXor(a, b)
        | InstKind::IntShl(a, b)
        | InstKind::IntShr(a, b)
        | InstKind::IntWrapAdd(a, b)
        | InstKind::IntWrapSub(a, b)
        | InstKind::IntWrapMul(a, b)
        | InstKind::IntRotL(a, b)
        | InstKind::IntRotR(a, b)
        | InstKind::IntCmp(_, a, b)
        | InstKind::DecAdd(a, b)
        | InstKind::DecSub(a, b)
        | InstKind::DecMul(a, b)
        | InstKind::DecDivExact(a, b)
        | InstKind::DecCmp(_, a, b)
        | InstKind::FloatAdd(a, b)
        | InstKind::FloatSub(a, b)
        | InstKind::FloatMul(a, b)
        | InstKind::FloatDiv(a, b)
        | InstKind::FloatCmp(_, a, b)
        | InstKind::BoolEq(a, b)
        | InstKind::BoolNe(a, b)
        | InstKind::StrEq(a, b)
        | InstKind::StrConcat(a, b)
        | InstKind::StrContains(a, b)
        | InstKind::StrStartsWith(a, b)
        | InstKind::StrEndsWith(a, b)
        | InstKind::StrSplit { str_val: a, sep: b }
        | InstKind::StrByteAt {
            str_val: a,
            index: b,
        }
        | InstKind::FsWriteBytes { path: a, data: b }
        | InstKind::PtrOffset { ptr: a, delta: b }
        | InstKind::PtrWrite { ptr: a, value: b }
        | InstKind::CryptoCtEq { a, b }
        | InstKind::VecPush { vec: a, value: b }
        | InstKind::BoxSet { boxed: a, value: b }
        | InstKind::VecGet { vec: a, index: b }
        | InstKind::SliceGet { slice: a, index: b }
        | InstKind::VecElemRef { vec: a, index: b }
        | InstKind::SliceElemRef { slice: a, index: b }
        | InstKind::MapGet { map: a, key: b }
        | InstKind::MapContainsKey { map: a, key: b }
        | InstKind::MapRemove { map: a, key: b }
        | InstKind::MakeDynamicMoney {
            currency: a,
            amount: b,
        } => vec![*a, *b],

        InstKind::VecSet { vec, index, value } => vec![*vec, *index, *value],
        InstKind::VecSwap { vec, i, j } => vec![*vec, *i, *j],
        InstKind::SliceSet { slice, index, value } => vec![*slice, *index, *value],
        InstKind::SliceSwap { slice, i, j } => vec![*slice, *i, *j],
        InstKind::MapInsert { map, key, value } => vec![*map, *key, *value],
        InstKind::SliceFromVec { vec: a, start: b, end: c }
        | InstKind::SliceSub { slice: a, start: b, end: c }
        | InstKind::ArenaAllocBytes { arena: a, size: b, align: c }
        | InstKind::ArenaAllocRaw { arena: a, size: b, align: c }
        | InstKind::CryptoCtSelect { choice: a, a: b, b: c } => vec![*a, *b, *c],

        InstKind::MakeClosure { env, .. } => env.iter().copied().collect(),
        InstKind::CallIndirect { callee, args } => {
            let mut out = Vec::with_capacity(1 + args.len());
            out.push(*callee);
            out.extend(args.iter().copied());
            out
        }
        InstKind::BatchStart { calls, arg, len } => vec![*calls, *arg, *len],
        InstKind::BatchNext { batch, index } => vec![*batch, *index],
        InstKind::BatchEnd(batch) => vec![*batch],
        InstKind::Sys { args, .. } => args.clone(),
        InstKind::ClosureEnvNew { fields, .. } => fields.clone(),

        InstKind::DecRound { val, scale, mode } => vec![*val, *scale, *mode],
        InstKind::DecDivRound {
            lhs,
            rhs,
            scale,
            mode,
        } => vec![*lhs, *rhs, *scale, *mode],
        InstKind::MoneyConvert {
            money,
            rate,
            scale,
            mode,
        } => vec![*money, *rate, *scale, *mode],
        InstKind::Call { args, .. } | InstKind::ExternCall { args, .. } => args.clone(),
        InstKind::StructNew { fields, .. } | InstKind::EnumNew { fields, .. } => fields.clone(),
        InstKind::TupleNew(elems) | InstKind::VecNew(elems) => elems.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velo_ir::{lower_program, verify_module};
    use velo_lexer::lex;
    use velo_parser::parse;
    use velo_resolve::resolve_program;
    use velo_semantic::check_program;
    use velo_span::FileId;

    fn run_ownership(src: &str) -> DiagnosticBag {
        let mut diags = DiagnosticBag::default();
        let tokens = lex(FileId(0), src, &mut diags);
        let prog = parse(&tokens, &mut diags);
        let res = resolve_program(&prog, &mut diags);
        let checked = check_program(&prog, &res, &mut diags);
        if diags.has_errors() {
            return diags;
        }
        let ir = lower_program("test", &prog, &res, &checked);
        assert!(verify_module(&ir).is_ok());
        check_ownership(&ir, &mut diags);
        diags
    }

    #[test]
    fn rejects_use_after_move_and_loop_move() {
        let d = run_ownership(
            r#"
fn consume(s: String) -> Unit effects [io.stdout] { print(s) }
fn main() -> Unit effects [io.stdout] {
    let msg = "hello"
    consume(msg)
    consume(msg)
}
"#,
        );
        assert!(d.items().iter().any(|x| x.code == "E0402"));

        let d_loop = run_ownership(
            r#"
fn consume(s: String) -> Unit effects [io.stdout] { print(s) }
fn main() -> Unit effects [io.stdout] {
    let msg = "once"
    let mut i = 0
    while i < 2 {
        consume(msg)
        i = i + 1
    }
}
"#,
        );
        assert!(d_loop.items().iter().any(|x| x.code == "E0402"));
    }

    #[test]
    fn rejects_conflicting_borrows_and_allows_multiple_immutable_borrows() {
        let bad = run_ownership(
            r#"
fn use_pair(a: &mut Int64, b: &Int64) -> Unit {}
fn main() -> Unit {
    let mut x = 10
    let r1 = &mut x
    let r2 = &x
    use_pair(r1, r2)
}
"#,
        );
        assert!(bad.items().iter().any(|x| x.code == "E0403"));

        let good = run_ownership(
            r#"
fn read(s: &String) -> Unit effects [io.stdout] { print(s) }
fn main() -> Unit effects [io.stdout] {
    let msg = "shared"
    let r1 = &msg
    let r2 = &msg
    read(r1)
    read(r2)
}
"#,
        );
        assert!(!good.has_errors(), "unexpected: {:?}", good.items());
    }

    #[test]
    fn rejects_dangling_reference_return() {
        let d = run_ownership(
            r#"
fn dangle() -> &Int64 {
    let x = 42
    return &x
}
"#,
        );
        assert!(d.items().iter().any(|x| x.code == "E0404"));
    }
}
