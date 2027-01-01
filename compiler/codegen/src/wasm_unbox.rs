//! Unboxed `Decimal` arithmetic for the WASM backend (VELO-SPEC-041).
//!
//! A boxed `Decimal` is a 24-byte record in linear memory that is never freed, so every `+`, `-`
//! or `*` costs an allocation. This module emits a *specialized copy* of a function in which
//! intermediate `Decimal`s live in WASM locals as a signed `i64` mantissa plus a scale (static
//! when inferred, otherwise in an `i32` local). Whenever an operation cannot be proven exact in
//! that representation, execution moves to the *generic copy* of the function right before the
//! failing instruction, and the exact 512-bit engine re-executes it: results never change.

use crate::llvm::{const_ints, dec_scale_hints};
use crate::wasm_bin::{BlockType, FuncBody, ValType};
use crate::wasm_loop::EdgeState;
use crate::wasm_region::{Regions, emit_region_end};
use crate::{EmitCtx, emit_inst};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use velo_diagnostics::Diagnostic;
use velo_ir::{CmpOp, FuncId, InstKind, Instruction, IrFunction, IrType, Terminator, ValueId};

/// Largest unboxed magnitude: the sum or difference of two such values never wraps in `i64`.
pub(crate) const LIM: i64 = (1 << 62) - 1;
/// `clz(a) + clz(b)` at or above this bound guarantees `|a * b| <= 2^61`.
pub(crate) const MIN_MUL_CLZ: i64 = 67;
/// Larger functions keep only the generic copy (code size).
const MAX_INSTS: usize = 4000;

#[derive(Clone, Copy, Debug)]
enum Scale {
    Static(u8),
    Slot(u32),
}

/// Unboxed SSA value or local.
#[derive(Clone, Copy, Debug)]
struct Unboxed {
    /// `i64` local holding the signed mantissa.
    m: u32,
    scale: Scale,
    /// Some generic instruction of the specialized copy needs the boxed form. Its usual `i32`
    /// slot then caches the box (`0` = not boxed yet), so a value is boxed at most once.
    demand: bool,
    /// The value is a `Result` known to be `Ok(mantissa)`.
    is_result: bool,
    /// Mantissa of a constant.
    konst: Option<i64>,
}

/// Which values and locals of a function stay unboxed.
pub(crate) struct Plan {
    vals: HashMap<ValueId, Unboxed>,
    locals: BTreeMap<u32, Unboxed>,
    ints: HashMap<u32, i64>,
    modes: HashMap<ValueId, i32>,
    hints: HashMap<u32, u8>,
    live_out: Vec<HashSet<ValueId>>,
    /// Scratch locals: operands `a` / `b` (mantissa, scale) and three `i64`.
    ta: u32,
    tb: u32,
    sa: u32,
    sb: u32,
    t0: u32,
    t1: u32,
    t2: u32,
    neg: u32,
    /// Handler index where the generic copy resumes after a deoptimization.
    resume: u32,
}

/// Types whose boxed form is a pointer to one immutable `Decimal` record.
fn is_decimal_box(ty: &IrType) -> bool {
    matches!(
        ty,
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. }
    )
}

fn small_const(d: &velo_rt_decimal::Decimal) -> Option<i64> {
    let (neg, mag, _) = d.into_sign_magnitude();
    let m = i64::try_from(mag).ok().filter(|m| *m <= LIM)?;
    Some(if neg { -m } else { m })
}

fn pow10(d: u8) -> i64 {
    10i64.pow(d as u32)
}

impl Plan {
    /// Builds the plan, or `None` when no intermediate `Decimal` would be saved.
    pub(crate) fn build(func: &IrFunction, b: &mut FuncBody, param_count: u32, regions: &Regions) -> Option<Plan> {
        let insts = || func.blocks.iter().flat_map(|bb| &bb.instructions);
        if insts().count() > MAX_INSTS
            || !insts().any(|i| {
                matches!(
                    i.kind,
                    InstKind::DecAdd(..)
                        | InstKind::DecSub(..)
                        | InstKind::DecMul(..)
                        | InstKind::DecDivRound { .. }
                        | InstKind::DecRound { .. }
                )
            })
        {
            return None;
        }
        let ints = const_ints(func);
        let modes: HashMap<ValueId, i32> = insts()
            .filter_map(|i| match i.kind {
                InstKind::ConstRoundingMode(m) => Some((i.result, m as i32)),
                _ => None,
            })
            .collect();
        let hints = dec_scale_hints(func);

        // Locals read or written other than by whole-value get/set stay boxed.
        let mut local_ok: HashSet<u32> = func
            .locals
            .iter()
            .filter(|l| is_decimal_box(&l.ty))
            .map(|l| l.id.0)
            .collect();
        for i in insts() {
            if let InstKind::Borrow { local, .. }
            | InstKind::BorrowField { local, .. }
            | InstKind::FieldSet { local, .. } = &i.kind
            {
                local_ok.remove(&local.0);
            }
        }

        // Least fixpoint of the unboxed values and locals.
        let mut native: HashSet<ValueId> = HashSet::new();
        let mut locals: HashSet<u32> = HashSet::new();
        loop {
            let before = (native.len(), locals.len());
            for i in insts() {
                let is_native = match &i.kind {
                    InstKind::ConstDecimal(d) => small_const(d).is_some(),
                    InstKind::DecAdd(..)
                    | InstKind::DecSub(..)
                    | InstKind::DecMul(..)
                    | InstKind::DecNeg(_)
                    | InstKind::DecFromI64(_) => true,
                    InstKind::DecDivRound { scale, mode, .. } | InstKind::DecRound { scale, mode, .. } => {
                        ints.get(&scale.0).is_some_and(|s| (0..=38).contains(s)) && modes.contains_key(mode)
                    }
                    InstKind::MakeMoney { amount: v, .. }
                    | InstKind::MakeRate { factor: v, .. }
                    | InstKind::MoneyAmount(v)
                    | InstKind::ResultUnwrap(v) => native.contains(v),
                    InstKind::LocalGet(l) => locals.contains(&l.0),
                    // The result of a region call is read before the region is released.
                    InstKind::Call { callee, .. } => {
                        regions.contains_key(callee) && is_decimal_box(&i.ty)
                    }
                    InstKind::LocalSet(l, v) => {
                        if local_ok.contains(&l.0) && native.contains(v) {
                            locals.insert(l.0);
                        }
                        false
                    }
                    _ => false,
                };
                if is_native {
                    native.insert(i.result);
                }
            }
            if before == (native.len(), locals.len()) {
                break;
            }
        }

        // Generic consumers need the boxed form; native consumers are what makes this worthwhile.
        let mut demand: HashSet<ValueId> = HashSet::new();
        let mut computed: HashSet<ValueId> = HashSet::new();
        let mut saves = false;
        for i in insts() {
            if native.contains(&i.result)
                && !matches!(i.kind, InstKind::ConstDecimal(_) | InstKind::LocalGet(_))
            {
                computed.insert(i.result);
            }
        }
        for bb in &func.blocks {
            for i in &bb.instructions {
                let aware = is_aware(i, &native, &locals, regions);
                i.kind.for_each_operand(|v| {
                    if native.contains(&v) {
                        if aware {
                            saves |= computed.contains(&v);
                        } else {
                            demand.insert(v);
                        }
                    }
                });
            }
            terminator_operand(&bb.terminator, |v| {
                if native.contains(&v) {
                    demand.insert(v);
                }
            });
        }
        if !saves {
            return None;
        }

        let mut local_demand: HashSet<u32> = HashSet::new();
        let mut local_scale: HashMap<u32, Option<u8>> = HashMap::new();
        for i in insts() {
            match &i.kind {
                InstKind::LocalGet(l) if demand.contains(&i.result) => {
                    local_demand.insert(l.0);
                }
                InstKind::LocalSet(l, v) if locals.contains(&l.0) => {
                    let s = hints.get(&v.0).copied();
                    let e = local_scale.entry(l.0).or_insert(s);
                    if *e != s {
                        *e = None;
                    }
                }
                _ => {}
            }
        }

        let mut slot = |ty| param_count + b.add_local(ty);
        let mut unboxed_locals = BTreeMap::new();
        // In order, so that the same program always compiles to the same bytes.
        for l in &locals.iter().copied().collect::<BTreeSet<u32>>() {
            let m = slot(ValType::I64);
            let scale = match local_scale.get(l).copied().flatten() {
                Some(s) => Scale::Static(s),
                None => Scale::Slot(slot(ValType::I32)),
            };
            unboxed_locals.insert(
                *l,
                Unboxed { m, scale, demand: local_demand.contains(l), is_result: false, konst: None },
            );
        }
        let mut vals = HashMap::new();
        for i in insts().filter(|i| native.contains(&i.result)) {
            let konst = match &i.kind {
                InstKind::ConstDecimal(d) => small_const(d),
                _ => None,
            };
            let known = match &i.kind {
                InstKind::ConstDecimal(d) => Some(d.into_sign_magnitude().2),
                InstKind::DecFromI64(_) => Some(0),
                InstKind::DecDivRound { scale, .. } | InstKind::DecRound { scale, .. } => {
                    Some(ints[&scale.0] as u8)
                }
                InstKind::LocalGet(l) => match unboxed_locals[&l.0].scale {
                    Scale::Static(s) => Some(s),
                    Scale::Slot(_) => None,
                },
                _ => hints.get(&i.result.0).copied(),
            };
            let m = slot(ValType::I64);
            let scale = match known {
                Some(s) => Scale::Static(s),
                None => Scale::Slot(slot(ValType::I32)),
            };
            vals.insert(
                i.result,
                Unboxed {
                    m,
                    scale,
                    demand: demand.contains(&i.result),
                    is_result: matches!(i.ty, IrType::Result(..)),
                    konst,
                },
            );
        }

        Some(Plan {
            live_out: live_out(func, &native),
            vals,
            locals: unboxed_locals,
            ints,
            modes,
            hints,
            ta: slot(ValType::I64),
            tb: slot(ValType::I64),
            sa: slot(ValType::I32),
            sb: slot(ValType::I32),
            t0: slot(ValType::I64),
            t1: slot(ValType::I64),
            t2: slot(ValType::I64),
            neg: slot(ValType::I32),
            resume: slot(ValType::I32),
        })
    }
}

impl Plan {
    /// Unboxed values live at the end of block `bi` whose box, if any, is on the heap.
    fn boxed_values(&self, bi: usize) -> impl Iterator<Item = ValueId> {
        let mut vals: Vec<ValueId> =
            self.live_out[bi].iter().copied().filter(|v| self.vals[v].konst.is_none()).collect();
        vals.sort_by_key(|v| v.0);
        vals.into_iter()
    }
}

/// Instructions of the specialized copy that read unboxed operands directly.
fn is_aware(i: &Instruction, native: &HashSet<ValueId>, locals: &HashSet<u32>, regions: &Regions) -> bool {
    match &i.kind {
        // Arguments are boxed inside the region, so they are released with it.
        InstKind::Call { callee, .. } => regions.contains_key(callee),
        InstKind::DecCmp(_, l, r) => native.contains(l) || native.contains(r),
        InstKind::ResultIsOk(v) | InstKind::ResultIsErr(v) => native.contains(v),
        InstKind::LocalSet(l, _) => locals.contains(&l.0),
        _ => native.contains(&i.result),
    }
}

fn terminator_operand(t: &Option<Terminator>, mut f: impl FnMut(ValueId)) {
    match t {
        Some(Terminator::Return(v)) | Some(Terminator::Branch { cond: v, .. }) => f(*v),
        Some(Terminator::Jump(_)) | Some(Terminator::Trap(_)) | None => {}
    }
}

/// Unboxed values live at the end of each block.
fn live_out(func: &IrFunction, native: &HashSet<ValueId>) -> Vec<HashSet<ValueId>> {
    let n = func.blocks.len();
    let mut live_in: Vec<HashSet<ValueId>> = vec![HashSet::new(); n];
    let mut out: Vec<HashSet<ValueId>> = vec![HashSet::new(); n];
    loop {
        let mut changed = false;
        for (idx, bb) in func.blocks.iter().enumerate().rev() {
            let mut live: HashSet<ValueId> = HashSet::new();
            match &bb.terminator {
                Some(Terminator::Jump(t)) => live.extend(&live_in[t.0 as usize]),
                Some(Terminator::Branch { then_bb, else_bb, .. }) => {
                    live.extend(&live_in[then_bb.0 as usize]);
                    live.extend(&live_in[else_bb.0 as usize]);
                }
                _ => {}
            }
            if live != out[idx] {
                out[idx] = live.clone();
                changed = true;
            }
            terminator_operand(&bb.terminator, |v| {
                if native.contains(&v) {
                    live.insert(v);
                }
            });
            for i in bb.instructions.iter().rev() {
                live.remove(&i.result);
                i.kind.for_each_operand(|v| {
                    if native.contains(&v) {
                        live.insert(v);
                    }
                });
            }
            if live != live_in[idx] {
                live_in[idx] = live;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

/// Mantissa and scale of an operand, ready to be pushed on the WASM stack.
#[derive(Clone, Copy)]
struct Operand {
    m: u32,
    konst: Option<i64>,
    scale: Scale,
}

struct Emitter<'a, 'b> {
    p: &'a Plan,
    ctx: &'a EmitCtx<'b>,
    b: &'a mut FuncBody,
    /// Failure flags (`i32`, non-zero = deoptimize) currently on the WASM stack.
    guards: u32,
    /// Unboxed values the generic copy still needs at the current instruction.
    live: Vec<ValueId>,
    /// The same, right after the current instruction.
    live_after: Vec<ValueId>,
    /// `resume` value of the current instruction.
    site: u32,
    used_site: bool,
    /// `resume` value of the next instruction, for a region call whose result does not fit.
    site_after: u32,
    used_after: bool,
    /// Handler of the shared deoptimization block and branch depth to the dispatch loop.
    deopt_pc: i32,
    loop_depth: u32,
    pc: u32,
}

impl Emitter<'_, '_> {
    fn slot(&self, v: ValueId) -> u32 {
        self.ctx.val_slots[&v].0
    }

    fn push_m(&mut self, o: Operand) {
        match o.konst {
            Some(k) => self.b.i64_const(k),
            None => self.b.local_get(o.m),
        }
    }

    fn push_scale(&mut self, s: Scale) {
        match s {
            Scale::Static(s) => self.b.i32_const(s as i32),
            Scale::Slot(l) => self.b.local_get(l),
        }
    }

    /// Consumes an `i64` and pushes "its magnitude exceeds `max`".
    fn guard_abs_gt(&mut self, max: i64) {
        self.b.i64_const(max);
        self.b.i64_add();
        self.b.i64_const(2 * max);
        self.b.i64_gt_u();
        self.guards += 1;
    }

    fn guard_always(&mut self) {
        self.b.i32_const(1);
        self.guards += 1;
    }

    /// Leaves for the generic copy if any pending guard is set.
    fn deopt_if_guarded(&mut self) {
        if self.guards == 0 {
            return;
        }
        for _ in 1..self.guards {
            self.b.i32_or();
        }
        self.guards = 0;
        self.used_site = true;
        self.b.if_(BlockType::Empty);
        let live = self.live.clone();
        self.leave(&live, self.site);
        self.b.end();
    }

    /// Boxes `live` and jumps to the generic copy at `site`, from one `if` inside the handler.
    fn leave(&mut self, live: &[ValueId], site: u32) {
        for &v in live {
            let u = self.p.vals[&v];
            if u.konst.is_some() {
                self.b.i32_const(self.ctx.const_ptr(v));
                self.b.local_set(self.slot(v));
            } else {
                if u.demand {
                    self.b.local_get(self.slot(v));
                    self.b.i32_eqz();
                    self.b.if_(BlockType::Empty);
                }
                self.box_into(u, self.slot(v));
                if u.demand {
                    self.b.end();
                }
            }
        }
        self.b.i32_const(site as i32);
        self.b.local_set(self.p.resume);
        self.b.i32_const(self.deopt_pc);
        self.b.local_set(self.pc);
        self.b.br(self.loop_depth + 1);
    }

    fn box_into(&mut self, u: Unboxed, slot: u32) {
        self.b.local_get(u.m);
        self.push_scale(u.scale);
        self.b.call(self.ctx.rt.dec_box);
        if u.is_result {
            self.b.i64_extend_i32_u();
            self.b.call(self.ctx.rt.res_ok);
        }
        self.b.local_set(slot);
    }

    /// Makes the boxed form of an unboxed value available in its usual slot.
    fn ensure_box(&mut self, v: ValueId) {
        let Some(&u) = self.p.vals.get(&v) else { return };
        debug_assert!(u.demand);
        if u.konst.is_none() {
            let slot = self.slot(v);
            self.b.local_get(slot);
            self.b.i32_eqz();
            self.b.if_(BlockType::Empty);
            self.box_into(u, slot);
            self.b.end();
        }
    }

    /// Reads an operand; a boxed one is loaded into the scratch pair `(m, s)` under guards.
    fn operand(&mut self, v: ValueId, m: u32, s: u32) -> Operand {
        if let Some(u) = self.p.vals.get(&v) {
            return Operand { m: u.m, konst: u.konst, scale: u.scale };
        }
        self.load_boxed(v, m, s)
    }

    /// Loads the boxed `Decimal` in the slot of `v`, pushing guards that it fits.
    fn load_boxed(&mut self, v: ValueId, m: u32, s: u32) -> Operand {
        let ptr = self.slot(v);
        let sign = self.p.t2;
        let b = &mut *self.b;
        b.local_get(ptr);
        b.i64_load(3, 8);
        b.i64_eqz();
        b.i32_eqz();
        b.local_get(ptr);
        b.i64_load(3, 0);
        b.local_tee(m);
        b.i64_const(LIM);
        b.i64_gt_u();
        self.guards += 2;
        // m = (m ^ -neg) + neg
        b.local_get(m);
        b.i64_const(0);
        b.local_get(ptr);
        b.i32_load(2, 20);
        b.i64_extend_i32_u();
        b.i64_sub();
        b.local_tee(sign);
        b.i64_xor();
        b.local_get(sign);
        b.i64_sub();
        b.local_set(m);
        b.local_get(ptr);
        b.i32_load(2, 16);
        let scale = match self.p.hints.get(&v.0) {
            Some(&k) => {
                b.i32_const(k as i32);
                b.i32_ne();
                self.guards += 1;
                Scale::Static(k)
            }
            None => {
                b.local_set(s);
                Scale::Slot(s)
            }
        };
        Operand { m, konst: None, scale }
    }

    /// Multiplies an operand by `10^d` into scratch `t`, guarding the result against `LIM`.
    fn align_static(&mut self, o: Operand, d: u8, t: u32) -> Operand {
        if d == 0 {
            return o;
        }
        if d > 18 {
            self.guard_always();
            return o;
        }
        let max = LIM / pow10(d);
        if let Some(k) = o.konst {
            if k.abs() > max {
                self.guard_always();
                return o;
            }
            return Operand { konst: Some(k * pow10(d)), ..o };
        }
        self.b.local_get(o.m);
        self.guard_abs_gt(max);
        self.b.local_get(o.m);
        self.b.i64_const(pow10(d));
        self.b.i64_mul();
        self.b.local_set(t);
        Operand { m: t, ..o }
    }

    /// `t = align(t, x - y)`; on failure `t` becomes `i64::MIN`.
    fn align_dynamic(&mut self, t: u32, x: u32, y: u32) {
        self.b.local_get(t);
        self.b.local_get(x);
        self.b.local_get(y);
        self.b.i32_sub();
        self.b.call(self.ctx.rt.dec_align);
        self.b.local_set(t);
    }

    fn copy_to_scratch(&mut self, x: Operand, y: Operand) {
        let p = self.p;
        for (o, m, s) in [(x, p.ta, p.sa), (y, p.tb, p.sb)] {
            self.push_m(o);
            self.b.local_set(m);
            self.push_scale(o.scale);
            self.b.local_set(s);
        }
    }

    /// Brings two operands to their larger scale. With dynamic scales a failed alignment yields
    /// `i64::MIN`, which the caller must reject.
    fn align_pair(&mut self, x: Operand, y: Operand) -> (Operand, Operand) {
        let p = self.p;
        if let (Scale::Static(a), Scale::Static(b)) = (x.scale, y.scale) {
            let s = a.max(b);
            let x = self.align_static(x, s - a, p.ta);
            let y = self.align_static(y, s - b, p.tb);
            let scale = Scale::Static(s);
            return (Operand { scale, ..x }, Operand { scale, ..y });
        }
        self.copy_to_scratch(x, y);
        self.b.local_get(p.sa);
        self.b.local_get(p.sb);
        self.b.i32_ne();
        self.b.if_(BlockType::Empty);
        self.b.local_get(p.sa);
        self.b.local_get(p.sb);
        self.b.i32_lt_s();
        self.b.if_(BlockType::Empty);
        self.align_dynamic(p.ta, p.sb, p.sa);
        self.b.local_get(p.sb);
        self.b.local_set(p.sa);
        self.b.else_();
        self.align_dynamic(p.tb, p.sa, p.sb);
        self.b.end();
        self.b.end();
        let scale = Scale::Slot(p.sa);
        (
            Operand { m: p.ta, konst: None, scale },
            Operand { m: p.tb, konst: None, scale },
        )
    }

    /// Stores the scale of a result (nothing to do when it is static) and resets its box.
    fn finish(&mut self, dst: ValueId, scale: Scale) {
        let u = self.p.vals[&dst];
        if let Scale::Slot(s) = u.scale {
            self.push_scale(scale);
            self.b.local_set(s);
        }
        if u.demand {
            self.b.i32_const(0);
            self.b.local_set(self.slot(dst));
        }
    }

    /// Specialized code for `inst`, or `false` when the generic code applies.
    fn inst(&mut self, inst: &Instruction) -> bool {
        let p = self.p;
        let dst = inst.result;
        match &inst.kind {
            InstKind::LocalSet(l, v) if p.locals.contains_key(&l.0) => {
                let u = p.locals[&l.0];
                let o = self.operand(*v, p.ta, p.sa);
                if let (Scale::Static(want), Scale::Slot(_)) = (u.scale, o.scale) {
                    self.push_scale(o.scale);
                    self.b.i32_const(want as i32);
                    self.b.i32_ne();
                    self.guards += 1;
                }
                self.deopt_if_guarded();
                self.push_m(o);
                self.b.local_set(u.m);
                if let Scale::Slot(s) = u.scale {
                    self.push_scale(o.scale);
                    self.b.local_set(s);
                }
                if u.demand {
                    match p.vals.get(v) {
                        Some(src) if src.konst.is_some() => self.b.i32_const(self.ctx.const_ptr(*v)),
                        Some(src) if !src.demand => self.b.i32_const(0),
                        _ => self.b.local_get(self.slot(*v)),
                    }
                    self.b.local_set(self.ctx.local_slots[l.0 as usize]);
                }
                self.b.i32_const(0);
                self.b.local_set(self.slot(dst));
                return true;
            }
            InstKind::DecCmp(op, l, r) if p.vals.contains_key(l) || p.vals.contains_key(r) => {
                let x = self.operand(*l, p.ta, p.sa);
                let y = self.operand(*r, p.tb, p.sb);
                let (x, y) = self.align_pair(x, y);
                if let Scale::Slot(_) = x.scale {
                    self.b.local_get(x.m);
                    self.guard_abs_gt(LIM);
                    self.b.local_get(y.m);
                    self.guard_abs_gt(LIM);
                }
                self.deopt_if_guarded();
                self.push_m(x);
                self.push_m(y);
                match op {
                    CmpOp::Eq => self.b.i64_eq(),
                    CmpOp::Ne => self.b.i64_ne(),
                    CmpOp::Lt => self.b.i64_lt_s(),
                    CmpOp::Le => self.b.i64_le_s(),
                    CmpOp::Gt => self.b.i64_gt_s(),
                    CmpOp::Ge => self.b.i64_ge_s(),
                }
                self.b.local_set(self.slot(dst));
                return true;
            }
            InstKind::Call { callee, args } if self.ctx.regions.contains_key(callee) => {
                self.region_call(dst, *callee, args);
                return true;
            }
            InstKind::ResultIsOk(v) | InstKind::ResultIsErr(v) if p.vals.contains_key(v) => {
                self.b.i32_const(matches!(inst.kind, InstKind::ResultIsOk(_)) as i32);
                self.b.local_set(self.slot(dst));
                return true;
            }
            _ => {}
        }
        let Some(&u) = p.vals.get(&dst) else { return false };
        match &inst.kind {
            InstKind::ConstDecimal(_) => {
                if u.demand {
                    self.b.i32_const(self.ctx.const_ptr(dst));
                    self.b.local_set(self.slot(dst));
                }
            }
            InstKind::LocalGet(l) => {
                let src = p.locals[&l.0];
                self.b.local_get(src.m);
                self.b.local_set(u.m);
                self.finish(dst, src.scale);
                if u.demand {
                    // Box the local, not the copy, so that a loop reuses one box.
                    let cache = self.ctx.local_slots[l.0 as usize];
                    self.b.local_get(cache);
                    self.b.i32_eqz();
                    self.b.if_(BlockType::Empty);
                    self.box_into(src, cache);
                    self.b.end();
                    self.b.local_get(cache);
                    self.b.local_set(self.slot(dst));
                }
            }
            InstKind::MakeMoney { amount: v, .. }
            | InstKind::MakeRate { factor: v, .. }
            | InstKind::MoneyAmount(v)
            | InstKind::ResultUnwrap(v) => {
                let o = self.operand(*v, p.ta, p.sa);
                self.push_m(o);
                self.b.local_set(u.m);
                self.finish(dst, o.scale);
            }
            InstKind::DecNeg(v) => {
                let o = self.operand(*v, p.ta, p.sa);
                self.deopt_if_guarded();
                self.b.i64_const(0);
                self.push_m(o);
                self.b.i64_sub();
                self.b.local_set(u.m);
                self.finish(dst, o.scale);
            }
            InstKind::DecFromI64(v) => {
                let src = self.slot(*v);
                self.b.local_get(src);
                self.guard_abs_gt(LIM);
                self.deopt_if_guarded();
                self.b.local_get(src);
                self.b.local_set(u.m);
                self.finish(dst, Scale::Static(0));
            }
            InstKind::DecAdd(l, r) | InstKind::DecSub(l, r) => {
                let x = self.operand(*l, p.ta, p.sa);
                let y = self.operand(*r, p.tb, p.sb);
                let (x, y) = self.align_pair(x, y);
                self.push_m(x);
                self.push_m(y);
                if let InstKind::DecAdd(..) = inst.kind {
                    self.b.i64_add();
                } else {
                    self.b.i64_sub();
                }
                // Also rejects `i64::MIN` from a failed dynamic alignment.
                self.b.local_tee(u.m);
                self.guard_abs_gt(LIM);
                self.deopt_if_guarded();
                self.finish(dst, x.scale);
            }
            InstKind::DecMul(l, r) => {
                let x = self.operand(*l, p.ta, p.sa);
                let y = self.operand(*r, p.tb, p.sb);
                self.mul_guard(x, y);
                let scale = match (x.scale, y.scale) {
                    (Scale::Static(a), Scale::Static(b)) => {
                        if a + b > 38 {
                            self.guard_always();
                        }
                        Scale::Static(a + b)
                    }
                    _ => {
                        self.push_scale(x.scale);
                        self.push_scale(y.scale);
                        self.b.i32_add();
                        self.b.local_tee(p.sa);
                        self.b.i32_const(38);
                        self.b.i32_gt_s();
                        self.guards += 1;
                        Scale::Slot(p.sa)
                    }
                };
                self.deopt_if_guarded();
                self.push_m(x);
                self.push_m(y);
                self.b.i64_mul();
                self.b.local_set(u.m);
                self.finish(dst, scale);
            }
            InstKind::DecDivRound { lhs, rhs, scale, mode } => {
                let x = self.operand(*lhs, p.ta, p.sa);
                let y = self.operand(*rhs, p.tb, p.sb);
                self.div_round(x, y, p.ints[&scale.0] as u8, p.modes[mode], u.m);
                self.finish(dst, Scale::Static(p.ints[&scale.0] as u8));
            }
            InstKind::DecRound { val, scale, mode } => {
                let x = self.operand(*val, p.ta, p.sa);
                let one = Operand { m: p.tb, konst: Some(1), scale: Scale::Static(0) };
                self.div_round(x, one, p.ints[&scale.0] as u8, p.modes[mode], u.m);
                self.finish(dst, Scale::Static(p.ints[&scale.0] as u8));
            }
            _ => unreachable!("unplanned unboxed instruction"),
        }
        true
    }

    /// Calls `callee` in a region (VELO-SPEC-042). Unboxed arguments are boxed inside it, and an
    /// unboxed result is loaded before everything is released, so the call leaves no garbage.
    fn region_call(&mut self, dst: ValueId, callee: FuncId, args: &[ValueId]) {
        let (rt, mark) = (self.ctx.rt, self.ctx.region_mark);
        let helper = self.ctx.regions[&callee];
        self.b.global_get(rt.heap_global);
        self.b.local_set(mark);
        for a in args {
            match self.p.vals.get(a) {
                Some(u) if u.konst.is_some() => self.b.i32_const(self.ctx.const_ptr(*a)),
                Some(u) => {
                    self.push_m(Operand { m: u.m, konst: None, scale: u.scale });
                    self.push_scale(u.scale);
                    self.b.call(rt.dec_box);
                    if u.is_result {
                        self.b.i64_extend_i32_u();
                        self.b.call(rt.res_ok);
                    }
                }
                None => self.b.local_get(self.slot(*a)),
            }
        }
        self.b.call(self.ctx.fn_map[&callee]);
        let slot = self.slot(dst);
        self.b.local_set(slot);
        let Some(&u) = self.p.vals.get(&dst) else {
            emit_region_end(self.b, rt, mark, slot, helper);
            return;
        };

        // The call must not run twice: when its result does not fit, keep it boxed and resume
        // the generic copy after the call.
        let o = self.load_boxed(dst, self.p.ta, self.p.sa);
        self.b.i32_or();
        self.guards = 0;
        self.b.if_(BlockType::Empty);
        emit_region_end(self.b, rt, mark, slot, helper);
        let after = self.live_after.clone();
        self.leave(&after, self.site_after);
        self.b.end();
        self.used_after = true;

        emit_region_end(self.b, rt, mark, slot, None);
        self.push_m(o);
        self.b.local_set(u.m);
        self.finish(dst, o.scale);
    }

    /// Guards that a product stays within `LIM`.
    fn mul_guard(&mut self, x: Operand, y: Operand) {
        match (x.konst, y.konst) {
            (Some(a), Some(b)) => {
                if a.checked_mul(b).is_none_or(|r| r.unsigned_abs() > LIM as u64) {
                    self.guard_always();
                }
            }
            (Some(k), None) | (None, Some(k)) => {
                if k != 0 {
                    self.b.local_get(if x.konst.is_none() { x.m } else { y.m });
                    self.guard_abs_gt(LIM / k.abs());
                }
            }
            (None, None) => {
                for o in [x, y] {
                    self.b.local_get(o.m);
                    self.b.local_get(o.m);
                    self.b.i64_const(63);
                    self.b.i64_shr_s();
                    self.b.i64_xor();
                    self.b.i64_clz();
                }
                self.b.i64_add();
                self.b.i64_const(MIN_MUL_CLZ);
                self.b.i64_lt_u();
                self.guards += 1;
            }
        }
    }

    /// `dst = |t|` for an operand.
    fn abs_into(&mut self, o: Operand, dst: u32) {
        let sign = self.p.t2;
        self.b.local_get(o.m);
        self.b.i64_const(63);
        self.b.i64_shr_s();
        self.b.local_set(sign);
        self.b.local_get(o.m);
        self.b.local_get(sign);
        self.b.i64_xor();
        self.b.local_get(sign);
        self.b.i64_sub();
        self.b.local_set(dst);
    }

    /// `dst = x / y` rounded to scale `ts`; a zero divisor goes to the engine (`Err`).
    fn div_round(&mut self, x: Operand, y: Operand, ts: u8, mode: i32, dst: u32) {
        let p = self.p;
        // Sign of the exact quotient.
        self.push_m(x);
        self.push_m(y);
        self.b.i64_xor();
        self.b.i64_const(0);
        self.b.i64_lt_s();
        self.b.local_set(p.neg);
        let magnitude = |e: &mut Self, o: Operand, t: u32| match o.konst {
            Some(k) => Operand { konst: Some(k.abs()), ..o },
            None => {
                e.abs_into(o, t);
                Operand { m: t, ..o }
            }
        };
        let (mut num, mut den);
        if let (Scale::Static(sx), Scale::Static(sy)) = (x.scale, y.scale) {
            num = magnitude(self, x, p.ta);
            den = magnitude(self, y, p.tb);
            let shift = ts as i32 + sy as i32 - sx as i32;
            if shift >= 0 {
                num = self.align_static(num, shift as u8, p.ta);
            } else {
                den = self.align_static(den, (-shift) as u8, p.tb);
            }
        } else {
            self.copy_to_scratch(x, y);
            num = Operand { m: p.ta, konst: None, scale: x.scale };
            den = Operand { m: p.tb, konst: None, scale: y.scale };
            self.abs_into(num, p.ta);
            self.abs_into(den, p.tb);
            // sb = ts + sb: the numerator grows by `sb - sa`, or the denominator by `sa - sb`.
            self.b.local_get(p.sb);
            self.b.i32_const(ts as i32);
            self.b.i32_add();
            self.b.local_set(p.sb);
            self.b.local_get(p.sb);
            self.b.local_get(p.sa);
            self.b.i32_ge_s();
            self.b.if_(BlockType::Empty);
            self.align_dynamic(p.ta, p.sb, p.sa);
            self.b.else_();
            self.align_dynamic(p.tb, p.sa, p.sb);
            self.b.end();
            for t in [p.ta, p.tb] {
                self.b.local_get(t);
                self.b.i64_const(0);
                self.b.i64_lt_s();
                self.guards += 1;
            }
        }
        match den.konst {
            Some(0) => self.guard_always(),
            Some(_) => {}
            None => {
                self.b.local_get(den.m);
                self.b.i64_eqz();
                self.guards += 1;
            }
        }
        self.deopt_if_guarded();

        if den.konst == Some(1) {
            self.push_m(num);
            self.b.local_set(p.t0);
        } else {
            // `Some(0)` always deoptimizes above; keep the division itself valid and unreachable.
            let (q, r2) = (p.t0, p.t1);
            self.push_m(num);
            self.push_m(den);
            self.b.i64_div_u();
            self.b.local_set(q);
            self.push_m(num);
            self.b.local_get(q);
            self.push_m(den);
            self.b.i64_mul();
            self.b.i64_sub();
            self.b.i64_const(1);
            self.b.i64_shl();
            self.b.local_set(r2);
            // Round-up flag from twice the remainder, like the engine.
            match mode {
                0 => {
                    // HalfUp
                    self.b.local_get(r2);
                    self.push_m(den);
                    self.b.i64_ge_u();
                }
                1 => {
                    // HalfEven
                    self.b.local_get(r2);
                    self.push_m(den);
                    self.b.i64_gt_u();
                    self.b.local_get(r2);
                    self.push_m(den);
                    self.b.i64_eq();
                    self.b.local_get(q);
                    self.b.i32_wrap_i64();
                    self.b.i32_and();
                    self.b.i32_or();
                }
                2 => self.b.i32_const(0), // Down
                _ => {
                    // Up, Floor, Ceiling: any remainder rounds, depending on the sign.
                    self.b.local_get(r2);
                    self.b.i64_eqz();
                    self.b.i32_eqz();
                    if mode == 4 {
                        self.b.local_get(p.neg);
                        self.b.i32_and();
                    } else if mode == 5 {
                        self.b.local_get(p.neg);
                        self.b.i32_eqz();
                        self.b.i32_and();
                    }
                }
            }
            self.b.i64_extend_i32_u();
            self.b.local_get(q);
            self.b.i64_add();
            self.b.local_set(q);
        }
        self.b.i64_const(0);
        self.b.local_get(p.t0);
        self.b.i64_sub();
        self.b.local_get(p.t0);
        self.b.local_get(p.neg);
        self.b.select();
        self.b.local_set(dst);
    }
}

/// Emits the whole function: specialized copy, deoptimization block and generic copy, all as
/// handlers of one dispatch loop.
pub(crate) fn emit_function(
    b: &mut FuncBody,
    p: &Plan,
    ctx: &EmitCtx<'_>,
    pc: u32,
    is_void_extern: bool,
) -> Result<(), Diagnostic> {
    let blocks = &ctx.func.blocks;
    let n = blocks.len();

    // Emit the specialized copy first (into a scratch body) to learn which sites exist. Branch
    // depths need the final handler count, so an upper bound is not enough: collect, then emit.
    let mut sites: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut scratch = FuncBody::new();
    emit_specialized(&mut scratch, p, ctx, pc, is_void_extern, 0, &BTreeMap::new(), &mut sites)?;

    // Generic handlers: one per block plus one per resume point.
    let deopt_pc = n;
    let mut next = n + 1;
    let mut block_pc: Vec<usize> = Vec::with_capacity(n);
    let mut resume_pc: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for bi in 0..n {
        block_pc.push(next);
        next += 1;
        for s in sites.range((bi, 0)..(bi + 1, 0)) {
            resume_pc.insert(*s, next);
            next += 1;
        }
    }
    let total = next;

    b.i32_const(0);
    b.local_set(pc);
    b.loop_(BlockType::Empty);
    for _ in 0..total {
        b.block(BlockType::Empty);
    }
    b.local_get(pc);
    let targets: Vec<u32> = (0..total as u32).collect();
    b.br_table(&targets, 0);

    emit_specialized(b, p, ctx, pc, is_void_extern, total, &resume_pc, &mut sites)?;

    // Shared deoptimization block: box every unboxed local and resume.
    b.end();
    for (l, u) in &p.locals {
        b.local_get(u.m);
        match u.scale {
            Scale::Static(s) => b.i32_const(s as i32),
            Scale::Slot(s) => b.local_get(s),
        }
        b.call(ctx.rt.dec_box);
        b.local_set(ctx.local_slots[*l as usize]);
    }
    b.local_get(p.resume);
    b.local_set(pc);
    b.br((total - 1 - deopt_pc) as u32);

    for (bi, bb) in blocks.iter().enumerate() {
        b.end();
        let mut handler = block_pc[bi];
        for (ii, inst) in bb.instructions.iter().enumerate() {
            if let Some(&h) = resume_pc.get(&(bi, ii)) {
                b.end(); // falls through from the previous handler
                handler = h;
            }
            emit_inst(b, inst, ctx)?;
        }
        if let Some(&h) = resume_pc.get(&(bi, bb.instructions.len())) {
            b.end();
            handler = h;
        }
        // A deoptimization boxes unboxed locals and values, possibly inside a loop region.
        ctx.loops.emit_edge(b, ctx, bi, &bb.terminator, || EdgeState {
            reboxed_locals: p.locals.keys().copied().collect(),
            extra_roots: p
                .boxed_values(bi)
                .map(|v| (ctx.val_slots[&v].0, ctx.val_slots[&v].1.clone()))
                .collect(),
            ..Default::default()
        });
        emit_terminator(b, &bb.terminator, ctx, pc, is_void_extern, (total - 1 - handler) as u32, |t| {
            block_pc[t] as i32
        });
    }
    b.end();
    b.unreachable();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_specialized(
    b: &mut FuncBody,
    p: &Plan,
    ctx: &EmitCtx<'_>,
    pc: u32,
    is_void_extern: bool,
    total: usize,
    resume_pc: &BTreeMap<(usize, usize), usize>,
    sites: &mut BTreeSet<(usize, usize)>,
) -> Result<(), Diagnostic> {
    for (bi, bb) in ctx.func.blocks.iter().enumerate() {
        b.end();
        let depth = total.saturating_sub(1 + bi) as u32;

        // Unboxed values needed from each instruction onwards (including the instruction).
        let mut live = p.live_out[bi].clone();
        terminator_operand(&bb.terminator, |v| {
            if p.vals.contains_key(&v) {
                live.insert(v);
            }
        });
        let sorted = |live: &HashSet<ValueId>| {
            let mut l: Vec<ValueId> = live.iter().copied().collect();
            l.sort_by_key(|v| v.0);
            l
        };
        let mut live_at: Vec<Vec<ValueId>> = vec![Vec::new(); bb.instructions.len() + 1];
        live_at[bb.instructions.len()] = sorted(&live);
        for (ii, inst) in bb.instructions.iter().enumerate().rev() {
            live.remove(&inst.result);
            inst.kind.for_each_operand(|v| {
                if p.vals.contains_key(&v) {
                    live.insert(v);
                }
            });
            live_at[ii] = sorted(&live);
        }

        for (ii, inst) in bb.instructions.iter().enumerate() {
            let mut e = Emitter {
                p,
                ctx,
                b: &mut *b,
                guards: 0,
                live: std::mem::take(&mut live_at[ii]),
                live_after: live_at[ii + 1].iter().copied().filter(|v| *v != inst.result).collect(),
                site: resume_pc.get(&(bi, ii)).copied().unwrap_or(0) as u32,
                used_site: false,
                site_after: resume_pc.get(&(bi, ii + 1)).copied().unwrap_or(0) as u32,
                used_after: false,
                deopt_pc: ctx.func.blocks.len() as i32,
                loop_depth: depth,
                pc,
            };
            if e.inst(inst) {
                debug_assert_eq!(e.guards, 0);
                if e.used_site {
                    sites.insert((bi, ii));
                }
                if e.used_after {
                    sites.insert((bi, ii + 1));
                }
            } else {
                let mut ops = Vec::new();
                inst.kind.for_each_operand(|v| ops.push(v));
                for v in ops {
                    e.ensure_box(v);
                }
                emit_inst(b, inst, ctx)?;
            }
        }
        if !matches!(&bb.terminator, Some(Terminator::Return(_)) if is_void_extern) {
            let mut e_ops = Vec::new();
            terminator_operand(&bb.terminator, |v| e_ops.push(v));
            for v in e_ops {
                let mut e = Emitter {
                    p,
                    ctx,
                    b: &mut *b,
                    guards: 0,
                    live: Vec::new(),
                    live_after: Vec::new(),
                    site: 0,
                    used_site: false,
                    site_after: 0,
                    used_after: false,
                    deopt_pc: 0,
                    loop_depth: depth,
                    pc,
                };
                e.ensure_box(v);
            }
        }
        ctx.loops.emit_edge(b, ctx, bi, &bb.terminator, || EdgeState {
            unboxed_locals: p.locals.keys().copied().collect(),
            caches: p
                .locals
                .iter()
                .filter(|(_, u)| u.demand)
                .map(|(l, _)| ctx.local_slots[*l as usize])
                .chain(p.boxed_values(bi).filter(|v| p.vals[v].demand).map(|v| ctx.val_slots[&v].0))
                .collect(),
            ..Default::default()
        });
        emit_terminator(b, &bb.terminator, ctx, pc, is_void_extern, depth, |t| t as i32);
    }
    Ok(())
}

/// Block terminator of a dispatch-loop handler; `target` maps a block index to its handler.
pub(crate) fn emit_terminator(
    b: &mut FuncBody,
    t: &Option<Terminator>,
    ctx: &EmitCtx<'_>,
    pc: u32,
    is_void_extern: bool,
    loop_depth: u32,
    target: impl Fn(usize) -> i32,
) {
    match t {
        Some(Terminator::Return(v)) => {
            if !is_void_extern {
                b.local_get(ctx.val_slots[v].0);
            }
            b.return_();
        }
        Some(Terminator::Jump(t)) => {
            b.i32_const(target(t.0 as usize));
            b.local_set(pc);
            b.br(loop_depth);
        }
        Some(Terminator::Branch { cond, then_bb, else_bb }) => {
            b.i32_const(target(then_bb.0 as usize));
            b.i32_const(target(else_bb.0 as usize));
            b.local_get(ctx.val_slots[cond].0);
            b.select();
            b.local_set(pc);
            b.br(loop_depth);
        }
        Some(Terminator::Trap(status)) => {
            b.i32_const(*status as i32);
            b.call(ctx.rt.trap);
            b.unreachable();
        }
        None => b.unreachable(),
    }
}
