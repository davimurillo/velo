//! Calls on several threads (VELO-SPEC-049).
//!
//! `.map`, `.filter` and `TaskGroup::run` announce their calls with `BatchStart`. If the calls may
//! run on other threads, the program asks the runtime for a batch; the runtime decides whether it
//! is worth it. Without a batch, the code makes the same calls it always made.

use super::NativeRegions;
use crate::llvm::{llvm_type, llvm_type_size_align};
use crate::wasm_region::is_movable;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use velo_ir::{FuncId, InstKind, Instruction, IrFunction, IrModule, IrType, SysOp, ValueId};

pub(crate) const DECLARATIONS: &str = "\
declare ptr @velo_abi_v0_10_batch_start(ptr, i64, i64, i32, ptr, ptr, ptr)
declare ptr @velo_abi_v0_10_batch_get(ptr, i64, ptr)
declare void @velo_abi_v0_10_batch_end(ptr)
";

/// A `BatchStart` whose calls may run on other threads.
pub(super) struct Batch {
    /// Type of the function or list of functions, and of the argument or list of arguments.
    calls: IrType,
    arg: IrType,
    /// Functions that may be called; the others make the batch run on one thread.
    targets: Vec<FuncId>,
    /// The only target is known, so there is nothing to check when the program runs.
    known: bool,
}

impl Batch {
    fn is_tasks(&self) -> bool {
        matches!(peel(&self.calls), IrType::Vec(_))
    }

    fn signature(&self) -> (&[IrType], &IrType) {
        let f = match peel(&self.calls) {
            IrType::Vec(f) => f,
            f => f,
        };
        let IrType::Fn { params, return_type } = f else { unreachable!("not a function: {f:?}") };
        (params, return_type)
    }

    fn result(&self) -> &IrType {
        self.signature().1
    }
}

fn peel(ty: &IrType) -> &IrType {
    match ty {
        IrType::Ref { inner, .. } => peel(inner),
        _ => ty,
    }
}

type Types = HashMap<ValueId, IrType>;

fn insts(f: &IrFunction) -> impl Iterator<Item = &Instruction> {
    f.blocks.iter().flat_map(|bb| &bb.instructions)
}

fn types(f: &IrFunction) -> Types {
    insts(f).map(|i| (i.result, i.ty.clone())).collect()
}

/// Finds the batches of the program, in order.
pub(super) fn find_batches(ir: &IrModule) -> Vec<((FuncId, ValueId), Batch)> {
    let starts = |i: &Instruction| matches!(i.kind, InstKind::BatchStart { .. });
    if !ir.functions.iter().any(|f| insts(f).any(starts)) {
        return vec![];
    }
    let closures = closures(ir);
    let unsafe_fns = unsafe_functions(ir, &closures);
    let mut out = vec![];
    for f in &ir.functions {
        let types = types(f);
        for i in insts(f) {
            let InstKind::BatchStart { calls, arg, .. } = &i.kind else { continue };
            let made = insts(f).find(|d| d.result == *calls).map(|d| &d.kind);
            let known = match made {
                Some(InstKind::MakeClosure { func, .. }) => Some(*func),
                _ => None,
            };
            let mut b = Batch {
                calls: types[calls].clone(),
                arg: types[arg].clone(),
                targets: vec![],
                known: known.is_some(),
            };
            let sig = match peel(&b.calls) {
                IrType::Vec(f) => f.as_ref(),
                f => f,
            };
            b.targets = closures
                .iter()
                .filter(|(id, ty)| known.map_or(ty == sig, |k| k == *id))
                .map(|(id, _)| *id)
                .filter(|id| !unsafe_fns.contains(id))
                .collect();
            if !b.targets.is_empty() && is_movable(ir, b.result(), true) {
                out.push(((f.id, i.result), b));
            }
        }
    }
    out
}

/// Functions used as values, with their type.
fn closures(ir: &IrModule) -> Vec<(FuncId, IrType)> {
    let mut out = vec![];
    for i in ir.functions.iter().flat_map(insts) {
        if let InstKind::MakeClosure { func, .. } = i.kind
            && !out.iter().any(|(f, _)| *f == func)
        {
            out.push((func, i.ty.clone()));
        }
    }
    out
}

/// Functions that must run on the main thread: those with effects and, among the ones used as
/// values, those that change something that outlives the call.
fn unsafe_functions(ir: &IrModule, closures: &[(FuncId, IrType)]) -> HashSet<FuncId> {
    let types: HashMap<FuncId, Types> = ir.functions.iter().map(|f| (f.id, types(f))).collect();
    let mut set: HashSet<FuncId> = ir
        .functions
        .iter()
        .filter(|f| {
            f.extern_abi.is_some()
                || insts(f).any(has_effect)
                || (closures.iter().any(|(c, _)| *c == f.id) && changes_shared(ir, f, &types[&f.id]))
        })
        .map(|f| f.id)
        .collect();
    loop {
        let before = set.len();
        for f in &ir.functions {
            let calls_unsafe = |i: &Instruction| match &i.kind {
                InstKind::Call { callee, .. } => set.contains(callee),
                InstKind::CallIndirect { callee, .. } => {
                    let ty = peel(&types[&f.id][callee]);
                    closures.iter().any(|(c, t)| t == ty && set.contains(c))
                }
                _ => false,
            };
            if !set.contains(&f.id) && insts(f).any(calls_unsafe) {
                set.insert(f.id);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

fn has_effect(i: &Instruction) -> bool {
    if let InstKind::Sys { op, .. } = i.kind {
        return !op.is_pure();
    }
    matches!(
        i.kind,
        InstKind::PrintStr(_)
            | InstKind::PrintInt(_)
            | InstKind::PrintDec(_)
            | InstKind::PrintBool(_)
            | InstKind::IoEprintStr(_)
            | InstKind::IoReadLineBytes
            | InstKind::FsReadBytes(_)
            | InstKind::FsWriteBytes { .. }
            | InstKind::FsExists(_)
            | InstKind::EnvArgs
            | InstKind::EnvVar(_)
            | InstKind::ProcessExit(_)
            | InstKind::CryptoRandomBytes(_)
            | InstKind::CryptoZeroize(_)
            | InstKind::ClockNowMs
            | InstKind::ExternCall { .. }
            | InstKind::UnsafeEffectBarrier
            | InstKind::TaskEffectBarrier
            | InstKind::CancelTokenNew
            | InstKind::CancelTokenCancel(_)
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
            | InstKind::ArenaAllocRaw { .. }
    )
}

/// The closure may change a captured value or an argument. Collections it makes are its own.
fn changes_shared(ir: &IrModule, f: &IrFunction, types: &Types) -> bool {
    // Values that cannot give access to a collection.
    let plain = |ty: &IrType| matches!(ty, IrType::CancelToken) || is_movable(ir, ty, false);
    let (mut values, mut locals) = (HashSet::<ValueId>::new(), HashSet::<u32>::new());
    loop {
        let before = values.len() + locals.len();
        for i in insts(f) {
            let shared = match &i.kind {
                InstKind::ParamGet(_) | InstKind::ClosureEnvGet { .. } => true,
                InstKind::LocalGet(l)
                | InstKind::Borrow { local: l, .. }
                | InstKind::BorrowField { local: l, .. } => locals.contains(&l.0),
                InstKind::LocalSet(l, v) => {
                    if values.contains(v) {
                        locals.insert(l.0);
                    }
                    false
                }
                InstKind::FieldSet { local, value, .. } => {
                    if values.contains(value) {
                        locals.insert(local.0);
                    }
                    false
                }
                // What a function returns by value belongs to the caller (VELO-SPEC-047).
                InstKind::Call { .. } | InstKind::CallIndirect { .. }
                    if is_movable(ir, &i.ty, true) =>
                {
                    false
                }
                InstKind::VecCopy(_) if is_movable(ir, &i.ty, true) => {
                    !matches!(&i.ty, IrType::Vec(e) if plain(e)) && uses(i, &values)
                }
                _ => uses(i, &values),
            };
            if shared && !plain(&i.ty) {
                values.insert(i.result);
            }
        }
        if values.len() + locals.len() == before {
            break;
        }
    }
    insts(f).any(|i| match &i.kind {
        InstKind::Borrow { local, mutable: true }
        | InstKind::BorrowField { local, mutable: true, .. }
        | InstKind::FieldSet { local, .. } => locals.contains(&local.0),
        InstKind::VecPush { vec: t, .. }
        | InstKind::VecPop(t)
        | InstKind::VecSet { vec: t, .. }
        | InstKind::VecSwap { vec: t, .. }
        | InstKind::SliceSet { slice: t, .. }
        | InstKind::SliceSwap { slice: t, .. }
        | InstKind::MapInsert { map: t, .. }
        | InstKind::MapRemove { map: t, .. }
        | InstKind::BoxSet { boxed: t, .. } => values.contains(t),
        InstKind::Sys { op: SysOp::BytesAppend | SysOp::BytesClear, args } => values.contains(&args[0]),
        // The callee may change what it receives unless it is borrowed immutably.
        InstKind::Call { args, .. } | InstKind::CallIndirect { args, .. } => {
            let read_only =
                |t: &IrType| matches!(t, IrType::Ref { mutable: false, .. } | IrType::Slice(_));
            args.iter().any(|a| values.contains(a) && !read_only(&types[a]))
        }
        _ => false,
    })
}

fn uses(i: &Instruction, values: &HashSet<ValueId>) -> bool {
    let mut found = false;
    i.kind.for_each_operand(|v| found |= values.contains(&v));
    found
}

impl NativeRegions<'_> {
    fn batch(&self, start: ValueId) -> Option<usize> {
        self.batches.iter().position(|(at, _)| *at == (self.current, start))
    }

    pub(crate) fn has_batch(&self, start: ValueId) -> bool {
        self.batch(start).is_some()
    }

    /// Stack slots of the batches of a function.
    pub(super) fn emit_batch_slots(&self, func: &IrFunction, out: &mut String) {
        for ((f, start), b) in &self.batches {
            if *f == func.id {
                let (c, a) = (llvm_type(&b.calls), llvm_type(&b.arg));
                writeln!(out, "  %bctx_{0} = alloca {{ {c}, {a} }}", start.0).unwrap();
                writeln!(out, "  %brange_{} = alloca {{ i64, i64 }}", start.0).unwrap();
            }
        }
    }

    pub(crate) fn emit_batch_start(
        &self,
        dst: u32,
        calls: ValueId,
        arg: ValueId,
        len: ValueId,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) {
        let Some(k) = self.batch(ValueId(dst)) else {
            writeln!(out, "  store i64 0, ptr %val_{dst}").unwrap();
            return;
        };
        let b = &self.batches[k].1;
        let (c, a) = (llvm_type(&b.calls), llvm_type(&b.arg));
        let (stride, _) = llvm_type_size_align(self.ir, b.result());
        let safe = if b.known { "any".to_string() } else { k.to_string() };
        let [cv, av, ap, n, p, pi] = [(); 6].map(|()| next_tmp());
        writeln!(
            out,
            "  %t{cv} = load {c}, ptr %val_{}
  store {c} %t{cv}, ptr %bctx_{dst}
  %t{av} = load {a}, ptr %val_{}
  %t{ap} = getelementptr inbounds {{ {c}, {a} }}, ptr %bctx_{dst}, i32 0, i32 1
  store {a} %t{av}, ptr %t{ap}
  %t{n} = load i64, ptr %val_{}
  %t{p} = call ptr @velo_abi_v0_10_batch_start(ptr @velo_batch_site_{k}, i64 %t{n}, i64 {stride}, \
i32 {}, ptr @velo_batch_body_{k}, ptr @velo_batch_safe_{safe}, ptr %bctx_{dst})
  %t{pi} = ptrtoint ptr %t{p} to i64
  store i64 %t{pi}, ptr %val_{dst}",
            calls.0,
            arg.0,
            len.0,
            i32::from(b.is_tasks()),
        )
        .unwrap();
    }

    /// Takes the result of the call from the batch. The code that follows makes the call when
    /// there is no batch, and then continues at the label returned.
    pub(crate) fn emit_batch_call(
        &mut self,
        batch: ValueId,
        index: ValueId,
        ty: &IrType,
        dst: u32,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) -> String {
        let (t, b) = (llvm_type(ty), batch.0);
        let [pi, none, p, i, r, v, lbl] = [(); 7].map(|()| next_tmp());
        writeln!(
            out,
            "  %t{pi} = load i64, ptr %val_{b}
  %t{none} = icmp eq i64 %t{pi}, 0
  br i1 %t{none}, label %bcall_{lbl}, label %bget_{lbl}
bget_{lbl}:
  %t{p} = inttoptr i64 %t{pi} to ptr
  %t{i} = load i64, ptr %val_{}
  %t{r} = call ptr @velo_abi_v0_10_batch_get(ptr %t{p}, i64 %t{i}, ptr %brange_{b})",
            index.0
        )
        .unwrap();
        if !self.is_flat(ty) {
            let h = self.helper(ty);
            let [lo, sp, size, here] = [(); 4].map(|()| next_tmp());
            writeln!(
                out,
                "  %t{lo} = load i64, ptr %brange_{b}
  %t{sp} = getelementptr inbounds {{ i64, i64 }}, ptr %brange_{b}, i32 0, i32 1
  %t{size} = load i64, ptr %t{sp}
  %t{here} = icmp eq i64 %t{size}, 0
  br i1 %t{here}, label %bown_{lbl}, label %bcopy_{lbl}
bcopy_{lbl}:
  call void @velo_region_move_{h}(ptr %t{r}, i64 %t{lo}, i64 %t{size}, i64 0)
  br label %bown_{lbl}
bown_{lbl}:"
            )
            .unwrap();
        }
        writeln!(
            out,
            "  %t{v} = load {t}, ptr %t{r}
  store {t} %t{v}, ptr %val_{dst}
  br label %bdone_{lbl}
bcall_{lbl}:"
        )
        .unwrap();
        format!("bdone_{lbl}")
    }

    pub(crate) fn emit_batch_end(
        &self,
        batch: ValueId,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) {
        if !self.has_batch(batch) {
            return;
        }
        let [pi, none, p, lbl] = [(); 4].map(|()| next_tmp());
        writeln!(
            out,
            "  %t{pi} = load i64, ptr %val_{}
  %t{none} = icmp eq i64 %t{pi}, 0
  br i1 %t{none}, label %bended_{lbl}, label %bend_{lbl}
bend_{lbl}:
  %t{p} = inttoptr i64 %t{pi} to ptr
  call void @velo_abi_v0_10_batch_end(ptr %t{p})
  br label %bended_{lbl}
bended_{lbl}:",
            batch.0
        )
        .unwrap();
    }

    /// The functions the runtime calls for each batch.
    pub(crate) fn emit_batches(&mut self, names: &HashMap<FuncId, String>, out: &mut String) {
        let batches = std::mem::take(&mut self.batches);
        if batches.iter().any(|(_, b)| b.known) {
            out.push_str("define internal i32 @velo_batch_safe_any(ptr %ctx, i64 %n) {\n  ret i32 1\n}\n");
        }
        for (k, (_, b)) in batches.iter().enumerate() {
            writeln!(out, "@velo_batch_site_{k} = internal global {{ i64, i64 }} zeroinitializer").unwrap();
            if !b.known {
                emit_safe(k, b, names, out);
            }
            self.emit_body(k, b, names, out);
        }
        self.batches = batches;
    }

    /// `body(ctx, from, to, out)`: makes the calls `[from, to)` and stores their results. Each
    /// call leaves in the region only what its result reaches.
    fn emit_body(&mut self, k: usize, b: &Batch, names: &HashMap<FuncId, String>, out: &mut String) {
        let mut n = 0;
        let mut next_tmp = || {
            n += 1;
            n
        };
        let (c, a) = (llvm_type(&b.calls), llvm_type(&b.arg));
        let (params, result) = b.signature();
        let (param, t) = (llvm_type(&params[0]), llvm_type(result));
        let (param_size, _) = llvm_type_size_align(self.ir, &params[0]);
        let (stride, _) = llvm_type_size_align(self.ir, result);
        writeln!(
            out,
            "define internal void @velo_batch_body_{k}(ptr %ctx, i64 %from, i64 %to, ptr %out) {{
entry:
  %calls = load {c}, ptr %ctx
  %ap = getelementptr inbounds {{ {c}, {a} }}, ptr %ctx, i32 0, i32 1
  %arg = load {a}, ptr %ap"
        )
        .unwrap();
        // First element of the list, of functions or of arguments.
        match (b.is_tasks(), peel(&b.arg)) {
            (true, _) => out.push_str("  %list = load ptr, ptr %calls\n"),
            (false, IrType::Slice(_) | IrType::MutSlice(_)) => {
                out.push_str("  %list = extractvalue %VeloSlice %arg, 0\n");
            }
            (false, _) => out.push_str("  %list = load ptr, ptr %arg\n"),
        }
        writeln!(
            out,
            "  br label %head
head:
  %i = phi i64 [ %from, %entry ], [ %next, %step ]
  %more = icmp ult i64 %i, %to
  br i1 %more, label %call, label %end
call:"
        )
        .unwrap();
        let mark = self.emit_top(out, &mut next_tmp);
        let (function, x) = if b.is_tasks() { ("%fn", "%arg") } else { ("%calls", "%x") };
        if b.is_tasks() {
            writeln!(
                out,
                "  %ep = getelementptr inbounds %VeloFn, ptr %list, i64 %i
  %fn = load %VeloFn, ptr %ep"
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "  %eo = mul i64 %i, {param_size}
  %ep = getelementptr inbounds i8, ptr %list, i64 %eo
  %x = load {param}, ptr %ep"
            )
            .unwrap();
        }
        let code = if b.known {
            names[&b.targets[0]].clone()
        } else {
            writeln!(out, "  %code = extractvalue %VeloFn {function}, 0").unwrap();
            "%code".to_string()
        };
        writeln!(
            out,
            "  %env = extractvalue %VeloFn {function}, 1
  %r = call {t} {code}(ptr %env, {param} {x})
  %ro = mul i64 %i, {stride}
  %rp = getelementptr inbounds i8, ptr %out, i64 %ro
  store {t} %r, ptr %rp"
        )
        .unwrap();
        let top = self.emit_top(out, &mut next_tmp);
        writeln!(
            out,
            "  %used = icmp ne ptr %t{top}, %t{mark}
  br i1 %used, label %release, label %step
release:"
        )
        .unwrap();
        if !self.is_flat(result) {
            self.emit_move_call(result, "%rp", mark, top, out, &mut next_tmp);
        }
        writeln!(
            out,
            "  call void @velo_abi_v0_10_region_slide(ptr %t{mark}, ptr %t{top})
  br label %step
step:
  %next = add i64 %i, 1
  br label %head
end:
  ret void
}}"
        )
        .unwrap();
    }
}

/// `safe(ctx, n)`: whether every function of the batch is one of its targets.
fn emit_safe(k: usize, b: &Batch, names: &HashMap<FuncId, String>, out: &mut String) {
    writeln!(out, "define internal i32 @velo_batch_safe_{k}(ptr %ctx, i64 %n) {{\nentry:").unwrap();
    if b.is_tasks() {
        out.push_str("  %v = load ptr, ptr %ctx\n  %list = load ptr, ptr %v\n  br label %head\n");
    } else {
        out.push_str("  br label %head\n");
    }
    let (count, list) = if b.is_tasks() { ("%n", "%list") } else { ("1", "%ctx") };
    writeln!(
        out,
        "head:
  %i = phi i64 [ 0, %entry ], [ %next, %good ]
  %more = icmp ult i64 %i, {count}
  br i1 %more, label %check, label %yes
check:
  %p = getelementptr inbounds %VeloFn, ptr {list}, i64 %i
  %code = load ptr, ptr %p"
    )
    .unwrap();
    for (j, f) in b.targets.iter().enumerate() {
        writeln!(
            out,
            "  %is_{j} = icmp eq ptr %code, {}
  br i1 %is_{j}, label %good, label %not_{j}
not_{j}:",
            names[f]
        )
        .unwrap();
    }
    out.push_str(
        "  ret i32 0
good:
  %next = add i64 %i, 1
  br label %head
yes:
  ret i32 1
}
",
    );
}
