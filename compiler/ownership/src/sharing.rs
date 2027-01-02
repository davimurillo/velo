//! Exclusive ownership of collections (VELO-SPEC-047).
//!
//! `Vec`, `HashMap`, `HashSet` and `Box` are handles: reading one from a field, an element or a
//! payload gives a *view* of memory that its owner still holds. Views are free and may be read,
//! but not stored where they could change the owner's data: that takes a `.clone()`, a borrow, or
//! moving a field out of a variable that is not used again. Everything happens at compile time.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use velo_diagnostics::{Diagnostic, DiagnosticBag};
use velo_ir::{InstKind, Instruction, IrFunction, IrModule, IrType, LocalId, Terminator, ValueId};
use velo_span::Span;

type Live = Vec<Vec<(HashSet<ValueId>, HashSet<LocalId>)>>;
type Path = Vec<u32>;

/// Where a view comes from: a path inside a local. `origin` tells two reads apart.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct View {
    local: u32,
    path: Path,
    /// The path goes on through an element or payload, so it cannot be extended with fields.
    closed: bool,
    origin: u32,
}

#[derive(Default, Clone, PartialEq)]
struct Facts {
    /// Places a reference or a view reaches.
    views: BTreeSet<View>,
    /// Belongs to the caller or to the closure: it can never be moved out.
    foreign: bool,
}

impl Facts {
    fn is_empty(&self) -> bool {
        self.views.is_empty() && !self.foreign
    }

    fn add(&mut self, other: &Facts) -> bool {
        let before = (self.views.len(), self.foreign);
        self.views.extend(other.views.iter().cloned());
        self.foreign |= other.foreign;
        before != (self.views.len(), self.foreign)
    }
}

fn is_reference(ty: &IrType) -> bool {
    matches!(ty, IrType::Ref { .. } | IrType::Slice(_) | IrType::MutSlice(_))
}

fn overlap(a: &[u32], b: &[u32]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

struct Checker<'a> {
    module: &'a IrModule,
    func: &'a IrFunction,
    /// Treat by-value parameters as belonging to the caller.
    foreign_params: bool,
    defs: HashMap<ValueId, &'a Instruction>,
    users: HashMap<ValueId, Vec<&'a Instruction>>,
    vals: HashMap<ValueId, Facts>,
    locals: Vec<Facts>,
}

pub(crate) fn check(
    module: &IrModule,
    func: &IrFunction,
    live_after: &Live,
    reachable: &[bool],
    preds: &[Vec<usize>],
    diags: &mut DiagnosticBag,
) {
    if func.name.starts_with("__clone_") {
        return;
    }
    let insts = || func.blocks.iter().flat_map(|b| &b.instructions);
    let mut known: HashMap<&IrType, bool> = HashMap::new();
    if !insts().any(|i| *known.entry(&i.ty).or_insert_with(|| module.holds_collection(&i.ty))) {
        return;
    }
    let c = Checker::new(module, func, false);
    c.report(live_after, reachable, preds, diags);
    // A function passed as a value may be handed elements that stay in their collection.
    for i in insts() {
        if let InstKind::Call { callee, .. } = &i.kind
            && func.name.starts_with("__thunk_")
            && let target = &module.functions[callee.0 as usize]
            && Checker::new(module, target, true).keeps_foreign_value()
        {
            diags.push(
                Diagnostic::error(
                    "E0402",
                    format!(
                        "`{}` keeps or changes the collection it receives, so it cannot be used as a value",
                        target.name
                    ),
                    i.span,
                )
                .with_help("make it take `&T`, or `.clone()` what it keeps"),
            );
        }
    }
}

impl<'a> Checker<'a> {
    fn new(module: &'a IrModule, func: &'a IrFunction, foreign_params: bool) -> Self {
        let insts = || func.blocks.iter().flat_map(|b| &b.instructions);
        let mut users: HashMap<ValueId, Vec<&Instruction>> = HashMap::new();
        for i in insts() {
            i.kind.for_each_operand(|v| users.entry(v).or_default().push(i));
        }
        let mut c = Checker {
            module,
            func,
            foreign_params,
            defs: insts().map(|i| (i.result, i)).collect(),
            users,
            vals: HashMap::new(),
            locals: vec![Facts::default(); func.locals.len()],
        };
        while c.propagate() {}
        c
    }

    fn keeps_foreign_value(&self) -> bool {
        let foreign = |v: &ValueId| self.vals.get(v).is_some_and(|f| f.foreign);
        self.func.blocks.iter().any(|b| {
            b.instructions.iter().any(|i| {
                let mut kept = false;
                i.kind.for_each_operand(|v| kept |= foreign(&v) && self.takes(i, v));
                kept
            }) || matches!(&b.terminator, Some(Terminator::Return(v)) if self.collection(*v) && foreign(v))
        })
    }

    fn collection(&self, v: ValueId) -> bool {
        self.defs.get(&v).is_some_and(|i| self.module.holds_collection(&i.ty))
    }

    fn is_closure(&self) -> bool {
        self.foreign_params || self.func.name.starts_with("__closure_")
    }

    /// A local the compiler added to pass a value along (`if`, `match`, `.get()`, `.filter()`).
    fn is_hidden(&self, l: LocalId) -> bool {
        let name = &self.func.locals[l.0 as usize].name;
        name.is_empty() || name.starts_with("__")
    }

    /// Facts of the value read by `i`, from those of its operands.
    fn facts_of(&self, i: &Instruction) -> Facts {
        let mut out = Facts::default();
        let from = |v: &ValueId, out: &mut Facts| {
            if let Some(f) = self.vals.get(v) {
                out.add(f);
            }
        };
        let close = |mut f: Facts| {
            f.views = f.views.into_iter().map(|v| View { closed: true, ..v }).collect();
            f
        };
        match &i.kind {
            InstKind::Borrow { local, .. } | InstKind::BorrowField { local, .. } => {
                let l = &self.func.locals[local.0 as usize];
                out.add(&self.locals[local.0 as usize]);
                if is_reference(&l.ty) {
                    // A reference parameter reaches memory of the caller.
                    out.foreign |= out.is_empty();
                } else {
                    let path = match &i.kind {
                        InstKind::BorrowField { path, .. } => path.clone(),
                        _ => Vec::new(),
                    };
                    let origin = i.result.0;
                    out.views.insert(View { local: local.0, path, closed: false, origin });
                }
            }
            InstKind::LocalGet(l) => {
                let local = &self.func.locals[l.0 as usize];
                if is_reference(&local.ty) || self.module.holds_collection(&local.ty) {
                    out.add(&self.locals[l.0 as usize]);
                    out.foreign |= out.is_empty() && is_reference(&local.ty);
                }
            }
            InstKind::ClosureEnvGet { .. } => out.foreign = self.module.holds_collection(&i.ty),
            InstKind::ParamGet(_) => {
                out.foreign = self.is_closure() && self.module.holds_collection(&i.ty);
            }
            InstKind::FieldGet { base, field_index } => {
                from(base, &mut out);
                let extend = |v: View| {
                    let mut v = v;
                    if !v.closed {
                        v.path.push(*field_index);
                    }
                    v
                };
                out.views = out.views.into_iter().map(extend).collect();
            }
            InstKind::VecGet { vec: v, .. }
            | InstKind::VecElemRef { vec: v, .. }
            | InstKind::SliceElemRef { slice: v, .. }
            | InstKind::VecCopy(v)
            | InstKind::SliceGet { slice: v, .. }
            | InstKind::SliceFromVec { vec: v, .. }
            | InstKind::SliceSub { slice: v, .. }
            | InstKind::MapGet { map: v, .. }
            | InstKind::EnumField { base: v, .. }
            | InstKind::MapValues(v)
            | InstKind::SliceAsImmut(v)
            | InstKind::BoxAsRef(v)
            | InstKind::BoxGet(v)
            | InstKind::OptionUnwrap(v)
            | InstKind::ResultUnwrap(v)
            | InstKind::ResultUnwrapErr(v) => {
                from(v, &mut out);
                out = close(out);
            }
            InstKind::Deref(v) => from(v, &mut out),
            InstKind::MakeSome(v) | InstKind::MakeOk(v) | InstKind::MakeErr(v) => {
                from(v, &mut out);
                out = close(out);
            }
            InstKind::StructNew { fields: vs, .. }
            | InstKind::ClosureEnvNew { fields: vs, .. }
            | InstKind::EnumNew { fields: vs, .. }
            | InstKind::TupleNew(vs)
            | InstKind::VecNew(vs) => {
                vs.iter().filter(|v| self.collection(**v)).for_each(|v| from(v, &mut out));
                out = close(out);
            }
            _ => {}
        }
        let keep = is_reference(&i.ty)
            || matches!(i.kind, InstKind::Borrow { .. } | InstKind::BorrowField { .. })
            || self.module.holds_collection(&i.ty);
        if keep { out } else { Facts::default() }
    }

    fn propagate(&mut self) -> bool {
        let mut changed = false;
        for bb in &self.func.blocks {
            for i in &bb.instructions {
                let f = self.facts_of(i);
                if !f.is_empty() {
                    changed |= self.vals.entry(i.result).or_default().add(&f);
                }
                match &i.kind {
                    InstKind::LocalSet(l, v) if !self.takes(i, *v) => {
                        if let Some(f) = self.vals.get(v) {
                            changed |= self.locals[l.0 as usize].add(f);
                        }
                    }
                    // `.filter()` and `.map()` collect into a hidden local.
                    InstKind::VecPush { vec, value } if !self.takes(i, *value) => {
                        if let (Some(f), Some(l)) = (self.vals.get(value), self.local_of(*vec)) {
                            changed |= self.locals[l.0 as usize].add(f);
                        }
                    }
                    _ => {}
                }
            }
        }
        changed
    }

    fn local_of(&self, v: ValueId) -> Option<LocalId> {
        match self.defs.get(&v)?.kind {
            InstKind::Borrow { local, .. } | InstKind::LocalGet(local) => Some(local),
            _ => None,
        }
    }

    /// Whether `i` stores its operand `v` where the program may change it.
    fn takes(&self, i: &Instruction, v: ValueId) -> bool {
        let stored = match &i.kind {
            InstKind::LocalSet(l, _) => self.func.locals[l.0 as usize].mutable && !self.is_hidden(*l),
            InstKind::VecPush { vec, value } => {
                *value == v && !self.local_of(*vec).is_some_and(|l| self.is_hidden(l))
            }
            InstKind::Call { .. } | InstKind::ExternCall { .. } | InstKind::BoxNew(_) => true,
            InstKind::VecSet { value, .. }
            | InstKind::SliceSet { value, .. }
            | InstKind::MapInsert { value, .. }
            | InstKind::FieldSet { value, .. }
            | InstKind::BoxSet { value, .. }
            | InstKind::PtrWrite { value, .. } => *value == v,
            _ => false,
        };
        stored && self.collection(v)
    }

    /// Paths of `base` that the users of the borrow `v` really read.
    fn touched(&self, v: ValueId, base: &Path, out: &mut Vec<Path>) {
        let users = self.users.get(&v).map_or(&[][..], Vec::as_slice);
        if users.is_empty() || !users.iter().all(|u| matches!(u.kind, InstKind::FieldGet { .. })) {
            out.push(base.clone());
            return;
        }
        for u in users {
            if let InstKind::FieldGet { field_index, .. } = u.kind {
                let mut p = base.clone();
                p.push(field_index);
                // Only a field read straight from the place narrows it further.
                if self.users.get(&u.result).is_some_and(|us| {
                    us.iter().all(|x| matches!(x.kind, InstKind::FieldGet { .. }))
                }) {
                    self.touched(u.result, &p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }

    /// The local and paths `i` uses directly.
    fn uses(&self, i: &Instruction) -> Option<(LocalId, Vec<Path>)> {
        match &i.kind {
            InstKind::LocalGet(l) => Some((*l, vec![Vec::new()])),
            InstKind::Borrow { local, .. } => {
                let mut out = Vec::new();
                self.touched(i.result, &Vec::new(), &mut out);
                Some((*local, out))
            }
            InstKind::BorrowField { local, path, .. } => {
                let mut out = Vec::new();
                self.touched(i.result, path, &mut out);
                Some((*local, out))
            }
            _ => None,
        }
    }

    fn place(&self, v: &View) -> String {
        let local = &self.func.locals[v.local as usize];
        let mut name = local.name.clone();
        let mut ty = local.ty.clone();
        for &i in &v.path {
            let IrType::Struct(id) = &ty else {
                name.push_str(&format!(".{i}"));
                let Some(t) = self.module.field_type_at(&ty, i) else { break };
                ty = t;
                continue;
            };
            let (field, t) = self.module.structs[id.0 as usize].fields[i as usize].clone();
            name.push_str(&format!(".{field}"));
            ty = t;
        }
        name
    }

    fn report(
        &self,
        live_after: &Live,
        reachable: &[bool],
        preds: &[Vec<usize>],
        diags: &mut DiagnosticBag,
    ) {
        type Moved = BTreeMap<(u32, Path), Span>;
        let n = self.func.blocks.len();
        let mut exits: Vec<Moved> = vec![Moved::new(); n];
        let entry = |exits: &[Moved], bi: usize| {
            let mut m = Moved::new();
            for &p in preds[bi].iter().filter(|p| reachable[**p]) {
                for (place, at) in &exits[p] {
                    m.entry(place.clone()).or_insert(*at);
                }
            }
            m
        };
        loop {
            let mut changed = false;
            for bi in (0..n).filter(|b| reachable[*b]) {
                let mut m = entry(&exits, bi);
                self.walk(bi, &mut m, live_after, None);
                // Positions may differ between rounds; only the places decide when to stop.
                if !m.keys().eq(exits[bi].keys()) {
                    exits[bi] = m;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for bi in (0..n).filter(|b| reachable[*b]) {
            let mut m = entry(&exits, bi);
            self.walk(bi, &mut m, live_after, Some(diags));
        }
    }

    fn walk(
        &self,
        bi: usize,
        moved: &mut BTreeMap<(u32, Path), Span>,
        live_after: &Live,
        mut diags: Option<&mut DiagnosticBag>,
    ) {
        let bb = &self.func.blocks[bi];
        for (k, i) in bb.instructions.iter().enumerate() {
            if let Some((l, paths)) = self.uses(i)
                && let Some(((_, p), at)) = moved
                    .iter()
                    .find(|((ml, mp), _)| *ml == l.0 && paths.iter().any(|p| overlap(p, mp)))
                && let Some(d) = diags.as_deref_mut()
            {
                let name = self.place(&View { local: l.0, path: p.clone(), closed: false, origin: 0 });
                d.push(
                    Diagnostic::error("E0402", format!("use of moved value `{name}`"), i.span)
                        .with_label(*at, format!("`{name}` moved here"))
                        .with_help("use `.clone()` there for an independent copy"),
                );
            }
            if let Some(d) = diags.as_deref_mut() {
                self.check_change(i, &live_after[bi][k], d);
                self.check_twice(i, d);
            }
            let mut taken: Vec<ValueId> = Vec::new();
            i.kind.for_each_operand(|v| {
                if self.takes(i, v) {
                    taken.push(v);
                }
            });
            for v in taken {
                self.take(v, i.span, Some(&live_after[bi][k]), moved, diags.as_deref_mut());
            }
            if let InstKind::LocalSet(l, _) = &i.kind {
                moved.retain(|(ml, _), _| *ml != l.0);
            }
            if let InstKind::FieldSet { local, path, .. } = &i.kind {
                moved.retain(|(ml, mp), _| *ml != local.0 || !mp.starts_with(path));
            }
        }
        if let Some(Terminator::Return(v)) = &bb.terminator
            && self.collection(*v)
        {
            let at = self.defs[v].span;
            self.take(*v, at, None, moved, diags);
        }
    }

    /// `v` is stored somewhere else: every place it views must give it up.
    fn take(
        &self,
        v: ValueId,
        at: Span,
        live: Option<&(HashSet<ValueId>, HashSet<LocalId>)>,
        moved: &mut BTreeMap<(u32, Path), Span>,
        diags: Option<&mut DiagnosticBag>,
    ) {
        let Some(f) = self.vals.get(&v) else { return };
        if f.is_empty() {
            return;
        }
        // Another view of the same place, still in use.
        let shared = live.and_then(|(vals, locals)| {
            let others = vals
                .iter()
                .filter(|x| **x != v)
                .filter_map(|x| self.vals.get(x))
                .chain(locals.iter().map(|l| &self.locals[l.0 as usize]));
            others.flat_map(|o| &o.views).find(|o| {
                f.views.iter().any(|m| {
                    m.local == o.local && m.origin != o.origin && overlap(&m.path, &o.path)
                })
            })
        });
        if let Some(d) = diags {
            let what = f.views.iter().next().map(|p| self.place(p));
            let message = match &what {
                _ if !f.foreign && shared.is_none() => None,
                Some(p) => Some(format!("cannot take a collection out of `{p}`, which still owns it")),
                None => Some("cannot take a collection that still belongs to its owner".to_string()),
            };
            if let Some(m) = message {
                d.push(Diagnostic::error("E0402", m, at).with_help(
                    "use `.clone()` for an independent copy, or `&` / `&mut` to work on the original",
                ));
                return;
            }
        }
        if !f.foreign {
            for m in &f.views {
                moved.insert((m.local, m.path.clone()), at);
            }
        }
    }

    /// One instruction that receives the same place twice: `f(s.v, s.v)`, `D { a: s.v, b: s.v }`.
    fn check_twice(&self, i: &Instruction, diags: &mut DiagnosticBag) {
        let literal = matches!(
            i.kind,
            InstKind::StructNew { .. }
                | InstKind::EnumNew { .. }
                | InstKind::TupleNew(_)
                | InstKind::VecNew(_)
        );
        if !literal && !matches!(i.kind, InstKind::Call { .. }) {
            return;
        }
        let mut operands = Vec::new();
        i.kind.for_each_operand(|v| operands.extend(self.vals.get(&v).map(|f| (v, f))));
        for (a, fa) in &operands {
            if !self.collection(*a) {
                continue;
            }
            for (_, fb) in operands.iter().filter(|(b, _)| b != a && (!literal || self.collection(*b))) {
                let again = fa.views.iter().find(|m| {
                    fb.views.iter().any(|o| {
                        m.local == o.local && m.origin != o.origin && overlap(&m.path, &o.path)
                    })
                });
                if let Some(m) = again {
                    let name = self.place(m);
                    diags.push(
                        Diagnostic::error(
                            "E0402",
                            format!("`{name}` is used twice here, and both would share its contents"),
                            i.span,
                        )
                        .with_help("use `.clone()` for one of them"),
                    );
                    return;
                }
            }
        }
    }

    /// Changing a place while a view of it is still in use would change the view.
    fn check_change(
        &self,
        i: &Instruction,
        live: &(HashSet<ValueId>, HashSet<LocalId>),
        diags: &mut DiagnosticBag,
    ) {
        let (local, path) = match &i.kind {
            InstKind::Borrow { local, mutable: true } => (local, &[][..]),
            InstKind::BorrowField { local, path, mutable: true } => (local, path.as_slice()),
            _ => return,
        };
        let views = live
            .0
            .iter()
            .filter(|v| **v != i.result && self.collection(**v))
            .filter_map(|v| self.vals.get(v))
            .chain(
                live.1
                    .iter()
                    .filter(|l| !is_reference(&self.func.locals[l.0 as usize].ty))
                    .map(|l| &self.locals[l.0 as usize]),
            )
            .flat_map(|f| &f.views);
        for v in views {
            if v.local == local.0 && v.origin != i.result.0 && overlap(&v.path, path) {
                let name = self.place(v);
                diags.push(
                    Diagnostic::error(
                        "E0403",
                        format!("cannot change `{name}` while a value read from it is still in use"),
                        i.span,
                    )
                    .with_help("use `.clone()` when reading it if you need the old contents"),
                );
                return;
            }
        }
    }
}
