//! Loop regions for the WASM backend (VELO-SPEC-045).
//!
//! At the end of an iteration, everything a loop allocated since it was entered is dead except
//! what the locals live at its header still reach. Once enough memory has piled up, the back edge
//! copies those locals down to the heap top recorded on entry and releases the rest.
//!
//! This is sound only if nothing older than the loop can point to memory allocated inside it.
//! Every instruction that can store a pointer must therefore target a local that is either moved
//! at the back edge or dead there; any other loop keeps its memory until the function returns.

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_region::{
    Regions, transitive, build_move_value, escaping_functions, is_movable, is_read_only,
    is_scalar, never_allocates,
};
use crate::wasm_runtime::RuntimeFuncs;
use crate::{EmitCtx, ir_to_valtype};
use std::collections::{BTreeSet, HashMap, HashSet};
use velo_ir::{
    FuncId, InstKind, Instruction, IrFunction, IrModule, IrType, LocalId, SysOp, Terminator, ValueId,
};

/// Memory a loop may pile up before releasing it: a fixed minimum, so that a small program fits in
/// 1 MiB, plus a fraction (`1 / 2^MEMORY_SHIFT`) of the memory the program already uses. A fixed
/// small limit made `veloc` 27% slower compiling itself. After a release the limit also grows with
/// what survived, so the copying stays proportional to the memory allocated.
const MIN_RELEASE: i32 = 256 * 1024;
const MEMORY_SHIFT: i32 = 3;
/// How much the limit grows with what survived: twice, or 8 times if less than half was released.
/// A loop that only fills a collection would otherwise spend its time copying it.
const GROWTH_SHIFT: i32 = 1;
const POOR_GROWTH_SHIFT: i32 = 3;

fn push_release_limit(b: &mut FuncBody) {
    b.memory_size();
    b.i32_const(16 - MEMORY_SHIFT); // pages to bytes, then the fraction
    b.i32_shl();
    b.i32_const(MIN_RELEASE);
    b.i32_add();
}

/// A natural loop that can release memory at its back edges.
pub(crate) struct Loop {
    pub(crate) header: usize,
    pub(crate) blocks: HashSet<usize>,
    /// Locals that may reach memory allocated inside the loop and are read again after it.
    pub(crate) moved: BTreeSet<u32>,
    /// Every local read before being written from the header on.
    live: BTreeSet<u32>,
}

/// Loops of the whole module and the helpers that move one value of each type.
pub(crate) struct Loops {
    funcs: HashMap<FuncId, Vec<Loop>>,
    /// `move(value, mark, delta) -> value`, by type.
    movers: HashMap<String, u32>,
    /// `slide(mark, top)`: moves `[top, heap)` down to `mark` and releases what follows.
    slide: u32,
}

/// Loops of one function, with the WASM locals holding their mark and release limit.
pub(crate) struct FuncLoops<'a> {
    loops: &'a [Loop],
    movers: &'a HashMap<String, u32>,
    slide: u32,
    slots: Vec<(u32, u32)>,
}

/// What differs between the generic and the specialized copy of a function (VELO-SPEC-041).
#[derive(Default)]
pub(crate) struct EdgeState {
    /// Locals held in registers: their boxes are neither moved nor kept.
    pub(crate) unboxed_locals: HashSet<u32>,
    /// Further boxed slots that outlive the iteration, with their type.
    pub(crate) extra_roots: Vec<(u32, IrType)>,
    /// Locals whose box may have been made inside the loop although it never writes them.
    pub(crate) reboxed_locals: HashSet<u32>,
    /// Cached boxes to forget (they are rebuilt on demand).
    pub(crate) caches: Vec<u32>,
}

/// The loops of each function that can release memory. `allocates` says which instructions of the
/// backend leave memory behind: a loop without any is not worth the check.
pub(crate) fn find_loops(
    ir: &IrModule,
    regions: &Regions,
    allocates: &dyn Fn(&Instruction) -> bool,
) -> HashMap<FuncId, Vec<Loop>> {
    let escaping = escaping_functions(ir);
    let allocating = transitive(ir, allocates);
    let loops = |f| Analysis::new(ir, f, regions, &escaping, &allocating, allocates).loops();
    ir.functions.iter().map(|f| (f.id, loops(f))).filter(|(_, l)| !l.is_empty()).collect()
}

pub(crate) fn build_loops(
    ir: &IrModule,
    m: &mut WasmModule,
    rt: &RuntimeFuncs,
    regions: &Regions,
) -> Loops {
    let funcs = find_loops(ir, regions, &|i| !never_allocates(i));
    let mut movers: HashMap<String, u32> = HashMap::new();
    for f in &ir.functions {
        let Some(loops) = funcs.get(&f.id) else { continue };
        let locals = loops.iter().flat_map(|l| &l.moved).map(|l| &f.locals[*l as usize].ty);
        // Values the specialized copy may box while inside a loop.
        let insts = f.blocks.iter().flat_map(|bb| &bb.instructions);
        let boxes = insts.map(|i| &i.ty).chain(f.locals.iter().map(|l| &l.ty));
        let boxes = boxes.filter(|t| is_boxed_decimal(t));
        for ty in locals.chain(boxes) {
            movers.entry(format!("{ty:?}")).or_insert_with(|| {
                let v = ir_to_valtype(ty);
                let idx = m.reserve_func(vec![v, ValType::I32, ValType::I32], vec![v]);
                m.set_func_body(idx, build_move_value(ir, rt, ty));
                idx
            });
        }
    }
    let slide = if funcs.is_empty() { 0 } else { build_slide(m, rt) };
    Loops { funcs, movers, slide }
}

fn is_boxed_decimal(ty: &IrType) -> bool {
    match ty {
        IrType::Result(ok, _) => is_boxed_decimal(ok),
        _ => matches!(
            ty,
            IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. }
        ),
    }
}

fn build_slide(m: &mut WasmModule, rt: &RuntimeFuncs) -> u32 {
    let mut b = FuncBody::new();
    let size = 2 + b.add_local(ValType::I32);
    b.global_get(rt.heap_global);
    b.local_get(1);
    b.i32_sub();
    b.local_set(size);
    b.local_get(0);
    b.local_get(1);
    b.local_get(size);
    b.call(rt.mem_copy); // forward copy, destination below source
    b.local_get(0);
    b.local_get(size);
    b.i32_add();
    b.call(rt.region_reset);
    let idx = m.reserve_func(vec![ValType::I32, ValType::I32], vec![]);
    m.set_func_body(idx, b);
    idx
}

impl Loops {
    pub(crate) fn for_function<'a>(
        &'a self,
        func: &IrFunction,
        b: &mut FuncBody,
        param_count: u32,
    ) -> FuncLoops<'a> {
        let loops = self.funcs.get(&func.id).map_or(&[][..], Vec::as_slice);
        let mut slot = || param_count + b.add_local(ValType::I32);
        let slots = loops.iter().map(|_| (slot(), slot())).collect();
        FuncLoops { loops, movers: &self.movers, slide: self.slide, slots }
    }
}

impl FuncLoops<'_> {
    /// Code for the jump that ends block `from`: opens a region when it enters a loop and, when
    /// it starts another iteration, releases memory if the limit was reached.
    pub(crate) fn emit_edge(
        &self,
        b: &mut FuncBody,
        ctx: &EmitCtx<'_>,
        from: usize,
        term: &Option<Terminator>,
        state: impl FnOnce() -> EdgeState,
    ) {
        let Some(Terminator::Jump(to)) = term else { return };
        let Some(i) = self.loops.iter().position(|l| l.header == to.0 as usize) else { return };
        let (l, (mark, limit)) = (&self.loops[i], self.slots[i]);
        let heap = ctx.rt.heap_global;
        if !l.blocks.contains(&from) {
            b.global_get(heap);
            b.local_set(mark);
            push_release_limit(b);
            b.local_set(limit);
            return;
        }

        let state = state();
        let (top, delta) = (ctx.tmp_ptr, ctx.tmp_ptr2);
        b.global_get(heap);
        b.local_get(mark);
        b.i32_sub();
        b.local_get(limit);
        b.i32_ge_u();
        b.if_(BlockType::Empty);
        b.global_get(heap);
        b.local_tee(top);
        b.local_get(mark);
        b.i32_sub();
        b.local_set(delta);

        let locals = l
            .moved
            .iter()
            .chain(l.live.iter().filter(|x| state.reboxed_locals.contains(x) && !l.moved.contains(x)))
            .filter(|x| !state.unboxed_locals.contains(x))
            .map(|x| (ctx.local_slots[*x as usize], ctx.func.locals[*x as usize].ty.clone()));
        for (slot, ty) in locals.chain(state.extra_roots) {
            b.local_get(slot);
            b.local_get(mark);
            b.local_get(delta);
            b.call(self.movers[&format!("{ty:?}")]);
            b.local_set(slot);
        }
        b.local_get(mark);
        b.local_get(top);
        b.call(self.slide);
        for slot in state.caches {
            b.i32_const(0);
            b.local_set(slot);
        }

        // limit = release limit + (retained << growth)
        let retained = top;
        b.global_get(heap);
        b.local_get(mark);
        b.i32_sub();
        b.local_tee(retained);
        b.i32_const(GROWTH_SHIFT);
        b.i32_const(POOR_GROWTH_SHIFT);
        b.local_get(retained);
        b.i32_const(1);
        b.i32_shl();
        b.local_get(delta);
        b.i32_lt_u();
        b.select();
        b.i32_shl();
        push_release_limit(b);
        b.i32_add();
        b.local_set(limit);
        b.end();
    }
}

fn successors(t: &Option<Terminator>) -> Vec<usize> {
    match t {
        Some(Terminator::Jump(t)) => vec![t.0 as usize],
        Some(Terminator::Branch { then_bb, else_bb, .. }) => {
            vec![then_bb.0 as usize, else_bb.0 as usize]
        }
        _ => Vec::new(),
    }
}

/// Visits the component types of `ty` (itself included) until `f` returns `true`.
fn any_type(ir: &IrModule, ty: &IrType, seen: &mut Vec<IrType>, f: &dyn Fn(&IrType) -> bool) -> bool {
    if f(ty) {
        return true;
    }
    if seen.contains(ty) {
        return false;
    }
    match ty {
        IrType::Option(t)
        | IrType::Vec(t)
        | IrType::Box(t)
        | IrType::Slice(t)
        | IrType::MutSlice(t)
        | IrType::Ref { inner: t, .. } => any_type(ir, t, seen, f),
        IrType::Result(a, b) | IrType::HashMap(a, b) => {
            any_type(ir, a, seen, f) || any_type(ir, b, seen, f)
        }
        IrType::Tuple(ts) => ts.iter().any(|t| any_type(ir, t, seen, f)),
        IrType::Struct(id) => {
            seen.push(ty.clone());
            ir.structs[id.0 as usize].fields.iter().any(|(_, t)| any_type(ir, t, seen, f))
        }
        IrType::Enum(id) => {
            seen.push(ty.clone());
            let variants = &ir.enums[id.0 as usize].variants;
            variants.iter().flat_map(|v| &v.fields).any(|t| any_type(ir, t, seen, f))
        }
        _ => false,
    }
}

/// A loop of the control-flow graph, before knowing whether it can release memory.
struct NaturalLoop {
    header: usize,
    blocks: HashSet<usize>,
    /// Blocks outside the loop that can lead to it.
    before: HashSet<usize>,
    /// Blocks every path to the header goes through.
    dominators: HashSet<usize>,
}

/// Where a store made inside a loop writes.
enum Store {
    /// Writes no pointers.
    Scalar,
    /// May write pointers into what this local owns.
    Pointers(Option<u32>),
}

struct Analysis<'a> {
    ir: &'a IrModule,
    func: &'a IrFunction,
    regions: &'a Regions,
    escaping: &'a HashSet<FuncId>,
    allocating: &'a HashSet<FuncId>,
    allocates: &'a dyn Fn(&Instruction) -> bool,
    callees: HashMap<FuncId, &'a IrFunction>,
    defs: HashMap<ValueId, (usize, &'a Instruction)>,
}

impl<'a> Analysis<'a> {
    fn new(
        ir: &'a IrModule,
        func: &'a IrFunction,
        regions: &'a Regions,
        escaping: &'a HashSet<FuncId>,
        allocating: &'a HashSet<FuncId>,
        allocates: &'a dyn Fn(&Instruction) -> bool,
    ) -> Self {
        let mut defs = HashMap::new();
        for (bi, bb) in func.blocks.iter().enumerate() {
            for i in &bb.instructions {
                defs.insert(i.result, (bi, i));
            }
        }
        let callees = ir.functions.iter().map(|f| (f.id, f)).collect();
        Analysis { ir, func, regions, escaping, allocating, allocates, callees, defs }
    }

    fn insts(&self) -> impl Iterator<Item = &'a Instruction> + use<'a> {
        self.func.blocks.iter().flat_map(|bb| &bb.instructions)
    }

    fn loops(&self) -> Vec<Loop> {
        let natural = self.natural_loops();
        if natural.is_empty() {
            return Vec::new();
        }
        let live_in = self.live_locals();
        natural
            .into_iter()
            .filter_map(|l| {
                let live = live_in[l.header].clone();
                let moved = self.moved_locals(&l, &live)?;
                Some(Loop { header: l.header, blocks: l.blocks, moved, live })
            })
            .collect()
    }

    /// The loops whose header is only reached through plain jumps.
    fn natural_loops(&self) -> Vec<NaturalLoop> {
        let blocks = &self.func.blocks;
        let n = blocks.len();
        // Reverse postorder of the reachable blocks.
        let mut order = Vec::new();
        let mut state = vec![false; n];
        let mut stack = vec![(0usize, successors(&blocks[0].terminator))];
        state[0] = true;
        while let Some((bi, succ)) = stack.last_mut() {
            match succ.pop() {
                Some(s) if !state[s] => {
                    state[s] = true;
                    let next = successors(&blocks[s].terminator);
                    stack.push((s, next));
                }
                Some(_) => {}
                None => {
                    order.push(*bi);
                    stack.pop();
                }
            }
        }
        order.reverse();
        let mut pos = vec![usize::MAX; n];
        for (i, b) in order.iter().enumerate() {
            pos[*b] = i;
        }
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &b in &order {
            for s in successors(&blocks[b].terminator) {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy), as positions in `order`.
        let mut idom = vec![usize::MAX; order.len()];
        idom[0] = 0;
        loop {
            let mut changed = false;
            for i in 1..order.len() {
                let mut new = usize::MAX;
                for p in &preds[order[i]] {
                    let mut p = pos[*p];
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    while p != new {
                        if p > new {
                            p = idom[p];
                        } else {
                            new = idom[new];
                        }
                    }
                }
                if idom[i] != new {
                    idom[i] = new;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let dominates = |h: usize, mut x: usize| {
            while x > h {
                x = idom[x];
            }
            x == h
        };

        let mut out = Vec::new();
        for (hp, &h) in order.iter().enumerate().skip(1) {
            let back: Vec<usize> =
                preds[h].iter().copied().filter(|p| dominates(hp, pos[*p])).collect();
            let plain =
                preds[h].iter().all(|p| matches!(blocks[*p].terminator, Some(Terminator::Jump(_))));
            if back.is_empty() || !plain {
                continue;
            }
            let reaching = |mut seen: HashSet<usize>, mut work: Vec<usize>| {
                while let Some(b) = work.pop() {
                    if seen.insert(b) {
                        work.extend(&preds[b]);
                    }
                }
                seen
            };
            let body = reaching(HashSet::from([h]), back);
            let mut before = reaching(HashSet::new(), preds[h].clone());
            before.retain(|b| !body.contains(b));
            let mut dominators = HashSet::from([order[0]]);
            let mut d = idom[hp];
            while d != 0 {
                dominators.insert(order[d]);
                d = idom[d];
            }
            out.push(NaturalLoop { header: h, blocks: body, before, dominators });
        }
        out
    }

    /// Locals read before being written, at the start of each block.
    fn live_locals(&self) -> Vec<BTreeSet<u32>> {
        let blocks = &self.func.blocks;
        let mut live_in = vec![BTreeSet::new(); blocks.len()];
        loop {
            let mut changed = false;
            for (bi, bb) in blocks.iter().enumerate().rev() {
                let mut live: BTreeSet<u32> = BTreeSet::new();
                for s in successors(&bb.terminator) {
                    live.extend(&live_in[s]);
                }
                for i in bb.instructions.iter().rev() {
                    match &i.kind {
                        InstKind::LocalSet(l, _) => {
                            live.remove(&l.0);
                        }
                        InstKind::LocalGet(l)
                        | InstKind::Borrow { local: l, .. }
                        | InstKind::BorrowField { local: l, .. }
                        | InstKind::FieldSet { local: l, .. } => {
                            live.insert(l.0);
                        }
                        _ => {}
                    }
                }
                if live != live_in[bi] {
                    live_in[bi] = live;
                    changed = true;
                }
            }
            if !changed {
                return live_in;
            }
        }
    }

    fn local_type(&self, l: u32) -> &'a IrType {
        &self.func.locals[l as usize].ty
    }

    fn contains(&self, ty: &IrType, f: &dyn Fn(&IrType) -> bool) -> bool {
        any_type(self.ir, ty, &mut Vec::new(), f)
    }

    fn has_reference(&self, ty: &IrType) -> bool {
        self.contains(ty, &is_reference)
    }

    /// No pointers inside, other than the block of the value itself.
    fn is_flat(&self, ty: &IrType) -> bool {
        !self.contains(ty, &|t| {
            !is_scalar(t)
                && !matches!(
                    t,
                    IrType::Tuple(_) | IrType::Struct(_) | IrType::Enum(_) | IrType::Option(_)
                )
        })
    }

    /// The locals to move at the back edge, or `None` when the loop cannot release memory (or has
    /// nothing to release).
    fn moved_locals(&self, lp: &NaturalLoop, live: &BTreeSet<u32>) -> Option<BTreeSet<u32>> {
        let mut allocates = false;
        let mut assigned: HashSet<u32> = HashSet::new();
        let mut stored: HashSet<u32> = HashSet::new();
        let mut mutated: HashSet<u32> = HashSet::new();
        for &bi in &lp.blocks {
            for i in &self.func.blocks[bi].instructions {
                allocates |= self.leaves_memory(i);
                match &i.kind {
                    InstKind::LocalSet(l, _) => {
                        assigned.insert(l.0);
                    }
                    InstKind::FieldSet { local, .. }
                    | InstKind::Borrow { local, mutable: true }
                    | InstKind::BorrowField { local, mutable: true, .. } => {
                        mutated.insert(local.0);
                    }
                    _ => {}
                }
                for s in self.stores(i)? {
                    if let Store::Pointers(target) = s {
                        stored.insert(target?);
                    }
                }
            }
        }
        if !allocates {
            return None;
        }

        // A block that receives pointers must belong to its local alone.
        for l in &stored {
            if !self.owns_its_memory(*l) {
                return None;
            }
        }
        let mut moved = BTreeSet::new();
        for &l in live {
            let ty = self.local_type(l);
            if is_scalar(ty) || !(assigned.contains(&l) || stored.contains(&l)) {
                continue;
            }
            if !is_movable(self.ir, ty, true)
                || (mutated.contains(&l) && !self.owns_its_memory(l))
                || !self.unshared_before(l, lp)
            {
                return None;
            }
            moved.insert(l);
        }
        Some(moved)
    }

    /// Whether the instruction may leave memory behind.
    fn leaves_memory(&self, i: &Instruction) -> bool {
        match &i.kind {
            InstKind::Call { callee, .. } => {
                self.allocating.contains(callee) && self.regions.get(callee) != Some(&None)
            }
            _ => (self.allocates)(i),
        }
    }

    /// Nothing obtained before the loop may still refer to the memory of local `l` when the loop
    /// runs: it would keep pointing to the old copy.
    fn unshared_before(&self, l: u32, lp: &NaturalLoop) -> bool {
        let ty = self.local_type(l);
        if !ty.is_aggregate() && !matches!(ty, IrType::Vec(_)) {
            return true; // immutable once built: old copies stay valid where they are
        }
        lp.before.iter().all(|&bi| {
            self.func.blocks[bi].instructions.iter().all(|i| match &i.kind {
                InstKind::Borrow { local, .. } | InstKind::BorrowField { local, .. }
                    if local.0 == l =>
                {
                    self.is_transient(i.result, lp)
                }
                InstKind::LocalGet(x) if x.0 == l && !ty.is_aggregate() => {
                    self.is_transient(i.result, lp)
                }
                // The value stored in the local must not be used on its own as well.
                InstKind::LocalSet(x, v) if x.0 == l => {
                    let mut uses = 0;
                    for u in self.insts() {
                        u.kind.for_each_operand(|o| uses += usize::from(o == *v));
                    }
                    uses == 1
                }
                _ => true,
            })
        })
    }

    /// `v`, defined before the loop, is neither stored anywhere nor available inside the loop.
    fn is_transient(&self, v: ValueId, lp: &NaturalLoop) -> bool {
        let home = self.defs[&v].0;
        let reaches_loop = lp.dominators.contains(&home);
        self.func.blocks.iter().enumerate().all(|(ui, bb)| {
            bb.instructions.iter().all(|u| {
                let mut uses = false;
                u.kind.for_each_operand(|o| uses |= o == v);
                !uses
                    || ((ui == home || !reaches_loop)
                        && !self.has_reference(&u.ty)
                        && match &u.kind {
                            InstKind::LocalSet(..) | InstKind::MakeClosure { .. } => false,
                            InstKind::FieldSet { value, .. }
                            | InstKind::VecPush { value, .. }
                            | InstKind::VecSet { value, .. }
                            | InstKind::SliceSet { value, .. }
                            | InstKind::BoxSet { value, .. }
                            | InstKind::MapInsert { value, .. } => *value != v,
                            _ => true,
                        })
            })
        })
    }

    /// The local whose memory `v` refers to, if it is known and not itself a reference.
    fn target(&self, v: ValueId) -> Option<u32> {
        let l = match &self.defs.get(&v)?.1.kind {
            InstKind::Borrow { local, .. }
            | InstKind::BorrowField { local, .. }
            | InstKind::LocalGet(local) => local.0,
            InstKind::VecElemRef { vec, .. } => return self.target(*vec),
            _ => return None,
        };
        (!self.has_reference(self.local_type(l))).then_some(l)
    }

    /// The stores an instruction makes, or `None` if it is not known to be safe in a loop.
    fn stores(&self, i: &Instruction) -> Option<Vec<Store>> {
        let one = |v: &ValueId| Some(vec![Store::Pointers(self.target(*v))]);
        let value_type = |v: &ValueId| &self.defs[v].1.ty;
        match &i.kind {
            InstKind::FieldSet { local: LocalId(l), value, .. } => {
                if self.is_flat(value_type(value)) {
                    return Some(vec![Store::Scalar]);
                }
                let owned = !self.has_reference(self.local_type(*l));
                Some(vec![Store::Pointers(owned.then_some(*l))])
            }
            InstKind::VecSet { vec: t, value, .. } | InstKind::SliceSet { slice: t, value, .. } => {
                if self.is_flat(value_type(value)) { Some(vec![Store::Scalar]) } else { one(t) }
            }
            // `push` may replace the buffer.
            InstKind::VecPush { vec: t, .. }
            | InstKind::MapInsert { map: t, .. }
            | InstKind::MapRemove { map: t, .. }
            | InstKind::BoxSet { boxed: t, .. } => one(t),
            InstKind::Sys { op: SysOp::BytesAppend, args } => one(&args[0]),
            InstKind::Sys { op: SysOp::FsRead | SysOp::BytesClear, .. } => Some(vec![Store::Scalar]),
            // These only rearrange or overwrite what the target already holds.
            InstKind::VecPop(_)
            | InstKind::VecSwap { .. }
            | InstKind::SliceSwap { .. }
            | InstKind::CryptoZeroize(_) => Some(vec![Store::Scalar]),
            InstKind::Call { callee, args } => {
                if self.escaping.contains(callee) {
                    return None;
                }
                let params = &self.callees.get(callee)?.params;
                let mut out = Vec::new();
                for ((_, ty), a) in params.iter().zip(args) {
                    let inner = match ty {
                        IrType::Ref { mutable: true, inner } | IrType::MutSlice(inner) => inner,
                        _ if is_read_only(self.ir, ty, &mut Vec::new()) => continue,
                        _ => return None,
                    };
                    if self.is_flat(inner) {
                        out.push(Store::Scalar);
                    } else if is_read_only(self.ir, inner, &mut Vec::new()) {
                        out.push(Store::Pointers(self.target(*a)));
                    } else {
                        return None;
                    }
                }
                Some(out)
            }
            InstKind::ExternCall { .. }
            | InstKind::CallIndirect { .. }
            | InstKind::BatchStart { .. }
            | InstKind::BatchNext { .. }
            | InstKind::BatchEnd(_)
            | InstKind::MakeClosure { .. }
            | InstKind::ClosureEnvNew { .. }
            | InstKind::ClosureEnvGet { .. }
            | InstKind::CancelTokenNew
            | InstKind::CancelTokenCancel(_)
            | InstKind::CancelTokenIsCancelled(_)
            | InstKind::TaskEffectBarrier
            | InstKind::UnsafeEffectBarrier
            | InstKind::PtrNull
            | InstKind::PtrOf(_)
            | InstKind::PtrIsNull(_)
            | InstKind::PtrCastConst(_)
            | InstKind::PtrOffset { .. }
            | InstKind::PtrRead(_)
            | InstKind::PtrWrite { .. }
            | InstKind::ArenaNew(_)
            | InstKind::ArenaCap(_)
            | InstKind::ArenaUsed(_)
            | InstKind::ArenaReset { .. }
            | InstKind::ArenaAllocBytes { .. }
            | InstKind::ArenaAllocRaw { .. } => None,
            // Everything else only reads its operands and writes fresh memory.
            _ => Some(Vec::new()),
        }
    }

    /// No other value shares the mutable memory of local `l`. Reading an element, field or payload
    /// does not copy a collection inside it, so only clearly fresh or moved values qualify.
    fn owns_its_memory(&self, l: u32) -> bool {
        self.local_is_fresh(l, &mut HashSet::new())
    }

    fn local_is_fresh(&self, l: u32, seen: &mut HashSet<u32>) -> bool {
        !seen.insert(l)
            || self.insts().all(|i| match &i.kind {
                InstKind::LocalSet(x, v) if x.0 == l => self.is_fresh(*v, seen),
                _ => true,
            })
    }

    fn is_fresh(&self, v: ValueId, seen: &mut HashSet<u32>) -> bool {
        let Some((_, i)) = self.defs.get(&v) else { return false };
        let shares = |t: &IrType| {
            matches!(
                t,
                IrType::Vec(_) | IrType::HashMap(..) | IrType::Box(_) | IrType::Result(..)
            ) || is_reference(t)
        };
        let plain = |t: &IrType| !self.contains(t, &shares);
        match &i.kind {
            InstKind::StructNew { fields: vs, .. }
            | InstKind::EnumNew { fields: vs, .. }
            | InstKind::TupleNew(vs)
            | InstKind::VecNew(vs) => {
                vs.iter().all(|v| plain(&self.defs[v].1.ty) || self.is_fresh(*v, seen))
            }
            InstKind::MakeSome(v) => plain(&self.defs[v].1.ty) || self.is_fresh(*v, seen),
            InstKind::VecCopy(_) => matches!(&i.ty, IrType::Vec(t) if plain(t)),
            InstKind::MakeNone | InstKind::MapNew | InstKind::MakeDynamicMoney { .. } => true,
            InstKind::StrSplit { .. } => true,
            InstKind::MapKeys(_) | InstKind::MapValues(_) => match &i.ty {
                IrType::Vec(t) => plain(t),
                _ => false,
            },
            InstKind::LocalGet(x) => {
                (i.ty.is_aggregate() && plain(&i.ty)) || self.local_is_fresh(x.0, seen)
            }
            InstKind::VecGet { .. }
            | InstKind::SliceGet { .. }
            | InstKind::FieldGet { .. }
            | InstKind::Deref(_) => i.ty.is_aggregate() && plain(&i.ty),
            InstKind::ParamGet(_) => plain(&i.ty) && !self.ir.is_type_copy(&i.ty),
            // `f()?` and `f().unwrap()`, if nothing else takes the content of that result.
            InstKind::ResultUnwrap(r) | InstKind::OptionUnwrap(r) => {
                let other_use = |u: &Instruction| {
                    let mut uses = false;
                    u.kind.for_each_operand(|o| uses |= o == *r);
                    uses && u.result != v
                        && !matches!(
                            u.kind,
                            InstKind::ResultIsOk(_)
                                | InstKind::ResultIsErr(_)
                                | InstKind::ResultUnwrapErr(_)
                                | InstKind::OptionIsSome(_)
                        )
                };
                let returned = |bb: &velo_ir::BasicBlock| {
                    matches!(bb.terminator, Some(Terminator::Return(x)) if x == *r)
                };
                self.defs.get(r).is_some_and(|(_, d)| {
                    matches!(d.kind, InstKind::Call { .. } | InstKind::ResultUnwrap(_))
                }) && self.is_fresh(*r, seen)
                    && !self.insts().any(other_use)
                    && !self.func.blocks.iter().any(returned)
            }
            // The result could be part of an argument.
            InstKind::Call { callee, .. } => self.callees.get(callee).is_some_and(|f| {
                f.name.starts_with("__clone_") ||
                f.params.iter().all(|(_, p)| {
                    !self.contains(p, &|t| *t == i.ty || matches!(t, IrType::MutSlice(_)))
                }) && (plain(&i.ty) || f.params.iter().all(|(_, p)| plain(p)))
            }),
            _ => false,
        }
    }
}

fn is_reference(t: &IrType) -> bool {
    matches!(
        t,
        IrType::Ref { .. }
            | IrType::Slice(_)
            | IrType::MutSlice(_)
            | IrType::RawPtr { .. }
            | IrType::OpaquePtr
            | IrType::Fn { .. }
            | IrType::Arena
            | IrType::CancelToken
    )
}
