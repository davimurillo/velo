//! Memory release in native code (VELO-SPEC-048).
//!
//! The runtime allocates from one region, like the linear memory of WASM, so the analysis of
//! VELO-SPEC-042 (calls) and VELO-SPEC-045 (loops) also applies here. What changes is how a
//! survivor moves: native aggregates are held by value, so only `String` and `Vec` point into the
//! region, and a helper per type adjusts those pointers in place.

use crate::llvm::{llvm_type, llvm_type_size_align};
use crate::wasm_loop::{Loop, find_loops};
use crate::wasm_region::{Regions, is_decimal_box, is_scalar, region_callees};
use std::collections::HashMap;
use std::fmt::Write as _;
use velo_ir::{FuncId, InstKind, Instruction, IrFunction, IrModule, IrType};

pub(crate) const DECLARATIONS: &str = "\
@velo_region_base = external global ptr
@velo_region_top = external global ptr
declare void @velo_abi_v0_10_region_init()
declare ptr @velo_abi_v0_10_region_clone(ptr, i64, i64)
declare void @velo_abi_v0_10_region_slide(ptr, ptr)
";

/// Same release policy as in WASM (VELO-SPEC-045 §2.1). An unoptimized compiler releases as soon as
/// it can, so that the tests exercise it.
const MIN_RELEASE: i64 = if cfg!(debug_assertions) { 64 } else { 256 * 1024 };
const MEMORY_SHIFT: i64 = if cfg!(debug_assertions) { 63 } else { 3 };
const GROWTH_SHIFT: i64 = 1;
const POOR_GROWTH_SHIFT: i64 = 3;

/// Instructions that take memory from the region. Missing one only means releasing less.
fn allocates(i: &Instruction) -> bool {
    matches!(
        i.kind,
        InstKind::StrConcat(..)
            | InstKind::StrToUpper(_)
            | InstKind::StrToLower(_)
            | InstKind::StrSplit { .. }
            | InstKind::StrAsBytes(_)
            | InstKind::StrFromUtf8(_)
            | InstKind::ToStr(_)
            | InstKind::MapKeys(_)
            | InstKind::MapValues(_)
            | InstKind::VecNew(_)
            | InstKind::VecPush { .. }
            | InstKind::VecCopy(_)
            | InstKind::BoxNew(_)
            | InstKind::ClosureEnvNew { .. }
            | InstKind::CancelTokenNew
            | InstKind::FsReadBytes(_)
            | InstKind::IoReadLineBytes
            | InstKind::EnvArgs
            | InstKind::EnvVar(_)
            | InstKind::CryptoRandomBytes(_)
    )
}

pub(crate) struct NativeRegions<'a> {
    ir: &'a IrModule,
    regions: Regions,
    loops: HashMap<FuncId, Vec<Loop>>,
    /// Types that need a helper; its number is the position.
    helpers: Vec<IrType>,
}

impl<'a> NativeRegions<'a> {
    pub(crate) fn new(ir: &'a IrModule, enabled: bool) -> Self {
        let mut r =
            NativeRegions { ir, regions: Regions::new(), loops: HashMap::new(), helpers: vec![] };
        if enabled {
            r.regions = region_callees(ir, allocates)
                .map(|f| (f.id, (!r.is_flat(&f.return_type)).then_some(0)))
                .collect();
            r.loops = find_loops(ir, &r.regions, &allocates);
        }
        r
    }

    /// The type holds no pointer that may have to move.
    fn is_flat(&self, ty: &IrType) -> bool {
        match ty {
            _ if is_scalar(ty) || is_decimal_box(ty) => true,
            IrType::Option(t) => self.is_flat(t),
            IrType::Result(ok, err) => self.is_flat(ok) && is_scalar(err),
            IrType::Tuple(ts) => ts.iter().all(|t| self.is_flat(t)),
            IrType::Struct(id) => {
                self.ir.structs[id.0 as usize].fields.iter().all(|(_, t)| self.is_flat(t))
            }
            IrType::Enum(_) => true, // only scalar payloads are movable
            _ => false,
        }
    }

    fn helper(&mut self, ty: &IrType) -> usize {
        self.helpers.iter().position(|t| t == ty).unwrap_or_else(|| {
            self.helpers.push(ty.clone());
            self.helpers.len() - 1
        })
    }

    /// Locals of each loop that have to move, with their type.
    fn moved(&self, func: &IrFunction, l: &Loop) -> Vec<(u32, IrType)> {
        let moved = l.moved.iter().map(|x| (*x, func.locals[*x as usize].ty.clone()));
        moved.filter(|(_, t)| !self.is_flat(t)).collect()
    }

    /// Stack slots of the function: mark and limit of each loop, and a copy of each value that
    /// moves, so that its own slot can still become a register.
    pub(crate) fn emit_slots(&self, func: &IrFunction, out: &mut String) {
        for (i, l) in self.loops.get(&func.id).into_iter().flatten().enumerate() {
            writeln!(out, "  %rmark_{i} = alloca ptr\n  %rlimit_{i} = alloca i64").unwrap();
            for (x, ty) in self.moved(func, l) {
                let t = llvm_type(&ty);
                writeln!(out, "  %rmove_{i}_{x} = alloca {t}").unwrap();
                // The release code reads it even on paths that have not set it yet.
                writeln!(out, "  store {t} zeroinitializer, ptr %loc_{x}").unwrap();
            }
        }
        for i in func.blocks.iter().flat_map(|bb| &bb.instructions) {
            if let InstKind::Call { callee, .. } = &i.kind
                && let Some(Some(_)) = self.regions.get(callee)
            {
                let (r, t) = (i.result.0, llvm_type(&i.ty));
                writeln!(out, "  %rres_{r} = alloca {t}").unwrap();
            }
        }
    }

    /// Before a call whose allocations die with it: returns the temporary with the mark.
    pub(crate) fn emit_call_start(
        &self,
        callee: FuncId,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) -> Option<u32> {
        self.regions.get(&callee)?;
        let mark = next_tmp();
        writeln!(out, "  %t{mark} = load ptr, ptr @velo_region_top").unwrap();
        Some(mark)
    }

    /// After the call: keeps what the result `%val_{dst}` reaches and releases the rest.
    pub(crate) fn emit_call_end(
        &mut self,
        ty: &IrType,
        mark: u32,
        dst: u32,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) {
        let [top, used, lbl] = [(); 3].map(|()| next_tmp());
        writeln!(out, "  %t{top} = load ptr, ptr @velo_region_top").unwrap();
        writeln!(out, "  %t{used} = icmp ne ptr %t{top}, %t{mark}").unwrap();
        writeln!(out, "  br i1 %t{used}, label %rend_{lbl}, label %rok_{lbl}").unwrap();
        writeln!(out, "rend_{lbl}:").unwrap();
        if !self.is_flat(ty) {
            self.emit_move(ty, &format!("%val_{dst}"), &format!("%rres_{dst}"), mark, top, out, next_tmp);
        }
        writeln!(out, "  call void @velo_abi_v0_10_region_slide(ptr %t{mark}, ptr %t{top})").unwrap();
        writeln!(out, "  br label %rok_{lbl}\nrok_{lbl}:").unwrap();
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_move(
        &mut self,
        ty: &IrType,
        slot: &str,
        copy: &str,
        mark: u32,
        top: u32,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) {
        let (t, h) = (llvm_type(ty), self.helper(ty));
        let [a, b] = [(); 2].map(|()| next_tmp());
        writeln!(out, "  %t{a} = load {t}, ptr {slot}\n  store {t} %t{a}, ptr {copy}").unwrap();
        writeln!(out, "  call void @velo_region_move_{h}(ptr {copy}, ptr %t{mark}, ptr %t{top})").unwrap();
        writeln!(out, "  %t{b} = load {t}, ptr {copy}\n  store {t} %t{b}, ptr {slot}").unwrap();
    }

    /// Code for the jump that ends block `from`: notes the mark when it enters a loop and, when
    /// it starts another iteration, releases memory if the limit was reached.
    pub(crate) fn emit_edge(
        &mut self,
        func: &IrFunction,
        from: u32,
        to: u32,
        out: &mut String,
        next_tmp: &mut impl FnMut() -> u32,
    ) {
        let Some(loops) = self.loops.get(&func.id) else { return };
        let Some(i) = loops.iter().position(|l| l.header == to as usize) else { return };
        let back = loops[i].blocks.contains(&(from as usize));
        let moved = self.moved(func, &loops[i]);
        if !back {
            let top = next_tmp();
            writeln!(out, "  %t{top} = load ptr, ptr @velo_region_top").unwrap();
            writeln!(out, "  store ptr %t{top}, ptr %rmark_{i}").unwrap();
            let limit = emit_limit(top, out, next_tmp);
            writeln!(out, "  store i64 %t{limit}, ptr %rlimit_{i}").unwrap();
            return;
        }
        let [top, mark, ti, mi, used, limit, full, lbl] = [(); 8].map(|()| next_tmp());
        writeln!(
            out,
            "  %t{top} = load ptr, ptr @velo_region_top
  %t{mark} = load ptr, ptr %rmark_{i}
  %t{ti} = ptrtoint ptr %t{top} to i64
  %t{mi} = ptrtoint ptr %t{mark} to i64
  %t{used} = sub i64 %t{ti}, %t{mi}
  %t{limit} = load i64, ptr %rlimit_{i}
  %t{full} = icmp uge i64 %t{used}, %t{limit}
  br i1 %t{full}, label %rel_{lbl}, label %rnext_{lbl}, !prof !{{!\"branch_weights\", i32 1, i32 1000}}
rel_{lbl}:"
        )
        .unwrap();
        for (x, ty) in &moved {
            let (slot, copy) = (format!("%loc_{x}"), format!("%rmove_{i}_{x}"));
            self.emit_move(ty, &slot, &copy, mark, top, out, next_tmp);
        }
        // limit = release limit + (kept << growth)
        let [new, ni, kept, twice, good, shift, extra, sum] = [(); 8].map(|()| next_tmp());
        writeln!(
            out,
            "  call void @velo_abi_v0_10_region_slide(ptr %t{mark}, ptr %t{top})
  %t{new} = load ptr, ptr @velo_region_top
  %t{ni} = ptrtoint ptr %t{new} to i64
  %t{kept} = sub i64 %t{ni}, %t{mi}
  %t{twice} = shl i64 %t{kept}, 1
  %t{good} = icmp ult i64 %t{twice}, %t{used}
  %t{shift} = select i1 %t{good}, i64 {GROWTH_SHIFT}, i64 {POOR_GROWTH_SHIFT}
  %t{extra} = shl i64 %t{kept}, %t{shift}"
        )
        .unwrap();
        let base = emit_limit(new, out, next_tmp);
        writeln!(
            out,
            "  %t{sum} = add i64 %t{base}, %t{extra}
  store i64 %t{sum}, ptr %rlimit_{i}
  br label %rnext_{lbl}
rnext_{lbl}:"
        )
        .unwrap();
    }

    /// `move_N(slot, mark, top)`: copies what the value in `slot` reaches in `[mark, top)` to the
    /// top of the region and leaves in `slot` the addresses it will have once slid to `mark`.
    pub(crate) fn emit_helpers(&mut self, out: &mut String) {
        let mut n = 0;
        while n < self.helpers.len() {
            let ty = self.helpers[n].clone();
            writeln!(
                out,
                "define internal void @velo_region_move_{n}(ptr %slot, ptr %mark, ptr %top) {{
  %ti = ptrtoint ptr %top to i64
  %mi = ptrtoint ptr %mark to i64
  %delta = sub i64 %ti, %mi
  %back = sub i64 0, %delta"
            )
            .unwrap();
            self.emit_helper_body(&ty, out);
            out.push_str("  ret void\n}\n");
            n += 1;
        }
    }

    fn emit_helper_body(&mut self, ty: &IrType, out: &mut String) {
        let fields = |tys: &[IrType]| -> Vec<(u32, IrType)> {
            tys.iter().enumerate().map(|(i, t)| (i as u32, t.clone())).collect()
        };
        let t = llvm_type(ty);
        match ty {
            IrType::String => out.push_str(
                "  %p = load ptr, ptr %slot
  %pi = ptrtoint ptr %p to i64
  %off = sub i64 %pi, %mi
  %in = icmp ult i64 %off, %delta
  br i1 %in, label %copy, label %done
copy:
  %lp = getelementptr inbounds i8, ptr %slot, i64 8
  %len = load i64, ptr %lp
  %q = call ptr @velo_abi_v0_10_region_clone(ptr %p, i64 %len, i64 %len)
  %r = getelementptr i8, ptr %q, i64 %back
  store ptr %r, ptr %slot
  br label %done
done:
",
            ),
            IrType::Vec(elem) => self.emit_vec_body(elem, out),
            IrType::Option(_) | IrType::Result(..) => {
                // Present when the tag is 1 (`Some`) or 0 (`Ok`).
                let (inner, index, tag) = match ty {
                    IrType::Option(t) => (t, 1, 1),
                    IrType::Result(t, _) => (t, 2, 0),
                    _ => unreachable!(),
                };
                let h = self.helper(inner);
                writeln!(
                    out,
                    "  %tag = load i32, ptr %slot
  %some = icmp eq i32 %tag, {tag}
  br i1 %some, label %full, label %done
full:
  %pp = getelementptr inbounds {t}, ptr %slot, i32 0, i32 {index}
  call void @velo_region_move_{h}(ptr %pp, ptr %mark, ptr %top)
  br label %done
done:"
                )
                .unwrap();
            }
            _ => {
                let parts = match ty {
                    IrType::Struct(id) => {
                        let fs = &self.ir.structs[id.0 as usize].fields;
                        fields(&fs.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>())
                    }
                    IrType::Tuple(ts) => fields(ts),
                    IrType::DynamicMoney => vec![(0, IrType::String)],
                    _ => unreachable!("not a movable type: {ty:?}"),
                };
                for (i, fty) in parts {
                    if self.is_flat(&fty) {
                        continue;
                    }
                    let h = self.helper(&fty);
                    writeln!(
                        out,
                        "  %f{i} = getelementptr inbounds {t}, ptr %slot, i32 0, i32 {i}
  call void @velo_region_move_{h}(ptr %f{i}, ptr %mark, ptr %top)"
                    )
                    .unwrap();
                }
            }
        }
    }

    /// The header is always copied: two variables may still share it, and adjusting it in place
    /// would adjust it twice. The buffer is copied unless it holds no pointers and ends before the
    /// mark; it may start before the mark and reach the region, since it grows in place.
    fn emit_vec_body(&mut self, elem: &IrType, out: &mut String) {
        let (size, _) = llvm_type_size_align(self.ir, elem);
        let flat = self.is_flat(elem);
        out.push_str(
            "  %v = load ptr, ptr %slot
  %none = icmp eq ptr %v, null
  br i1 %none, label %done, label %head
head:
  %h = call ptr @velo_abi_v0_10_region_clone(ptr %v, i64 32, i64 32)
  %hr = getelementptr i8, ptr %h, i64 %back
  store ptr %hr, ptr %slot
  %data = load ptr, ptr %h
  %lp = getelementptr inbounds i8, ptr %h, i64 8
  %len = load i64, ptr %lp
  %cp = getelementptr inbounds i8, ptr %h, i64 16
  %cap = load i64, ptr %cp
",
        );
        writeln!(out, "  %used = mul i64 %len, {size}\n  %bytes = mul i64 %cap, {size}").unwrap();
        if flat {
            out.push_str(
                "  %di = ptrtoint ptr %data to i64
  %de = add i64 %di, %bytes
  %before = icmp ule i64 %de, %mi
  %after = icmp uge i64 %di, %ti
  %away = or i1 %before, %after
  br i1 %away, label %done, label %body
body:
",
            );
        }
        out.push_str(
            "  %d = call ptr @velo_abi_v0_10_region_clone(ptr %data, i64 %used, i64 %bytes)
  %dr = getelementptr i8, ptr %d, i64 %back
  store ptr %dr, ptr %h
",
        );
        if flat {
            out.push_str("  br label %done\ndone:\n");
            return;
        }
        let h = self.helper(elem);
        writeln!(
            out,
            "  br label %next
next:
  %i = phi i64 [ 0, %head ], [ %i1, %each ]
  %more = icmp ult i64 %i, %used
  br i1 %more, label %each, label %done
each:
  %e = getelementptr inbounds i8, ptr %d, i64 %i
  call void @velo_region_move_{h}(ptr %e, ptr %mark, ptr %top)
  %i1 = add i64 %i, {size}
  br label %next
done:"
        )
        .unwrap();
    }
}

/// `MIN_RELEASE` plus a fraction of the memory in use when the top is `%t{top}`.
fn emit_limit(top: u32, out: &mut String, next_tmp: &mut impl FnMut() -> u32) -> u32 {
    let [base, bi, ti, used, part, limit] = [(); 6].map(|()| next_tmp());
    writeln!(
        out,
        "  %t{base} = load ptr, ptr @velo_region_base
  %t{bi} = ptrtoint ptr %t{base} to i64
  %t{ti} = ptrtoint ptr %t{top} to i64
  %t{used} = sub i64 %t{ti}, %t{bi}
  %t{part} = lshr i64 %t{used}, {MEMORY_SHIFT}
  %t{limit} = add i64 %t{part}, {MIN_RELEASE}"
    )
    .unwrap();
    limit
}
