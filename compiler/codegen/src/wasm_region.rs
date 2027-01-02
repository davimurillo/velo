//! Call regions for the WASM backend (VELO-SPEC-042).
//!
//! Linear memory is only bump-allocated. When a callee cannot keep a reference to anything it
//! allocates (no mutable or raw references in its parameters, no FFI, no raw memory writes), all
//! its allocations are dead on return except the result. The caller therefore records the heap
//! top before the call and, afterwards, moves the result down to that mark and releases the rest.
//! Released memory is cleared, so `alloc` keeps returning zeroed memory.

use crate::wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use crate::wasm_runtime::RuntimeFuncs;
use crate::{
    emit_wasm_load, emit_wasm_store, ir_to_valtype, wasm_field_offset, wasm_option_payload_offset,
    wasm_type_layout,
};
use std::collections::{HashMap, HashSet};
use velo_ir::{FuncId, InstKind, Instruction, IrFunction, IrModule, IrType};

/// Functions called inside a region, with the helper that moves their result (`None` when the
/// result holds no pointers).
pub(crate) type Regions = HashMap<FuncId, Option<u32>>;

/// Finds the callees eligible for a region and emits their result-moving helpers.
pub(crate) fn build_regions(ir: &IrModule, m: &mut WasmModule, rt: &RuntimeFuncs) -> Regions {
    let mut helpers: HashMap<String, u32> = HashMap::new();
    let mut regions = Regions::new();
    for f in region_callees(ir, |i| !never_allocates(i)) {
        let helper = (!is_scalar(&f.return_type)).then(|| {
            *helpers.entry(format!("{:?}", f.return_type)).or_insert_with(|| {
                let v = ir_to_valtype(&f.return_type);
                let idx = m.reserve_func(vec![v, ValType::I32], vec![v]);
                m.set_func_body(idx, build_move_result(ir, rt, &f.return_type));
                idx
            })
        });
        regions.insert(f.id, helper);
    }
    regions
}

/// The functions whose allocations are all dead when they return, except their result.
pub(crate) fn region_callees(
    ir: &IrModule,
    allocates: impl Fn(&Instruction) -> bool,
) -> impl Iterator<Item = &IrFunction> {
    let escapes = escaping_functions(ir);
    let allocates = transitive(ir, allocates);
    ir.functions.iter().filter(move |f| {
        f.extern_abi.is_none()
            && !escapes.contains(&f.id)
            && allocates.contains(&f.id)
            && f.params.iter().all(|(_, t)| is_read_only(ir, t, &mut Vec::new()))
            && is_movable(ir, &f.return_type, false)
    })
}

/// Functions that may store a pointer where no parameter or result shows it.
pub(crate) fn escaping_functions(ir: &IrModule) -> HashSet<FuncId> {
    transitive(ir, |i| {
        matches!(
            i.kind,
            InstKind::ExternCall { .. }
                | InstKind::PtrOf(_)
                | InstKind::PtrWrite { .. }
                | InstKind::ArenaNew(_)
                | InstKind::ArenaReset { .. }
                | InstKind::ArenaAllocBytes { .. }
                | InstKind::ArenaAllocRaw { .. }
        )
    })
}

/// Functions that satisfy `pred` in some instruction, directly or through calls. An indirect call
/// may reach any function, so it counts as soon as one function of the module satisfies `pred`.
pub(crate) fn transitive(ir: &IrModule, pred: impl Fn(&Instruction) -> bool) -> HashSet<FuncId> {
    let insts = |f: &IrFunction| -> Vec<Instruction> {
        f.blocks.iter().flat_map(|bb| bb.instructions.iter().cloned()).collect()
    };
    let bodies: Vec<(FuncId, Vec<Instruction>)> =
        ir.functions.iter().map(|f| (f.id, insts(f))).collect();
    let mut set: HashSet<FuncId> =
        bodies.iter().filter(|(_, b)| b.iter().any(&pred)).map(|(id, _)| *id).collect();
    loop {
        let before = set.len();
        for (id, body) in &bodies {
            if !set.contains(id)
                && body.iter().any(|i| match &i.kind {
                    InstKind::Call { callee, .. } => set.contains(callee),
                    InstKind::CallIndirect { .. } => !set.is_empty(),
                    _ => false,
                })
            {
                set.insert(*id);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

/// Instructions known not to allocate; anything not listed is assumed to allocate.
pub(crate) fn never_allocates(i: &Instruction) -> bool {
    match &i.kind {
        InstKind::LocalGet(_)
        | InstKind::Deref(_)
        | InstKind::FieldGet { .. }
        | InstKind::VecGet { .. }
        | InstKind::SliceGet { .. } => matches!(
            i.ty,
            IrType::Unit
                | IrType::Bool
                | IrType::I8
                | IrType::I16
                | IrType::I32
                | IrType::I64
                | IrType::U8
                | IrType::U16
                | IrType::U32
                | IrType::U64
                | IrType::F64
                | IrType::Decimal
                | IrType::Money(_)
                | IrType::Rate { .. }
                | IrType::String
                | IrType::Vec(_)
                | IrType::Slice(_)
                | IrType::MutSlice(_)
                | IrType::HashMap(..)
                | IrType::Box(_)
        ),
        InstKind::ConstUnit
        | InstKind::ConstBool(_)
        | InstKind::ConstInt(_)
        | InstKind::ConstDecimal(_)
        | InstKind::ConstFloat64(_)
        | InstKind::ConstString(_)
        | InstKind::ConstRoundingMode(_)
        | InstKind::ConstError(_)
        | InstKind::ParamGet(_)
        | InstKind::LocalSet(..)
        | InstKind::Borrow { .. }
        | InstKind::BorrowField { .. }
        | InstKind::IntAdd(..)
        | InstKind::IntSub(..)
        | InstKind::IntMul(..)
        | InstKind::IntDiv(..)
        | InstKind::IntRem(..)
        | InstKind::IntNeg(_)
        | InstKind::IntCmp(..)
        | InstKind::IntBitAnd(..)
        | InstKind::IntBitOr(..)
        | InstKind::IntBitXor(..)
        | InstKind::IntBitNot(_)
        | InstKind::IntShl(..)
        | InstKind::IntShr(..)
        | InstKind::IntWrapAdd(..)
        | InstKind::IntWrapSub(..)
        | InstKind::IntWrapMul(..)
        | InstKind::IntRotL(..)
        | InstKind::IntRotR(..)
        | InstKind::IntCast { .. }
        | InstKind::DecCmp(..)
        | InstKind::BoolNot(_)
        | InstKind::BoolEq(..)
        | InstKind::BoolNe(..)
        | InstKind::StrEq(..)
        | InstKind::StrLen(_)
        | InstKind::VecLen(_)
        | InstKind::VecSet { .. }
        | InstKind::VecSwap { .. }
        | InstKind::VecElemRef { .. }
        | InstKind::SliceElemRef { .. }
        | InstKind::SliceFromVec { .. }
        | InstKind::SliceSub { .. }
        | InstKind::SliceLen(_)
        | InstKind::SliceSet { .. }
        | InstKind::SliceSwap { .. }
        | InstKind::SliceAsImmut(_)
        | InstKind::ResultIsOk(_)
        | InstKind::ResultIsErr(_)
        | InstKind::OptionIsSome(_)
        | InstKind::EnumTag(_)
        | InstKind::MoneyAmount(_)
        | InstKind::MakeMoney { .. }
        | InstKind::MakeRate { .. }
        | InstKind::CryptoZeroize(_)
        | InstKind::CryptoCtEq { .. }
        | InstKind::CryptoCtSelect { .. }
        | InstKind::Assert { .. }
        // Calls are resolved by `transitive`.
        | InstKind::Call { .. } => true,
        _ => false,
    }
}

pub(crate) fn is_scalar(ty: &IrType) -> bool {
    matches!(
        ty,
        IrType::Unit
            | IrType::Bool
            | IrType::I8
            | IrType::I16
            | IrType::I32
            | IrType::I64
            | IrType::U8
            | IrType::U16
            | IrType::U32
            | IrType::U64
            | IrType::F64
            | IrType::RoundingMode
            | IrType::DecimalError
            | IrType::Error
    )
}

pub(crate) fn is_decimal_box(ty: &IrType) -> bool {
    matches!(
        ty,
        IrType::Decimal | IrType::DecimalFixed { .. } | IrType::Money(_) | IrType::Rate { .. }
    )
}

/// A parameter of this type gives the callee no way to store a pointer where the caller can
/// still see it: it is borrowed immutably, copied, or moved into the callee.
pub(crate) fn is_read_only(ir: &IrModule, ty: &IrType, seen: &mut Vec<IrType>) -> bool {
    if is_scalar(ty) || is_decimal_box(ty) || seen.contains(ty) {
        return true;
    }
    match ty {
        IrType::String | IrType::DynamicMoney => true,
        IrType::Option(t) | IrType::Vec(t) | IrType::Box(t) | IrType::Slice(t) => {
            is_read_only(ir, t, seen)
        }
        IrType::Ref { mutable, inner } => !mutable && is_read_only(ir, inner, seen),
        IrType::Result(a, b) | IrType::HashMap(a, b) => {
            is_read_only(ir, a, seen) && is_read_only(ir, b, seen)
        }
        IrType::Tuple(ts) => ts.iter().all(|t| is_read_only(ir, t, seen)),
        IrType::Struct(id) => {
            seen.push(ty.clone());
            ir.structs[id.0 as usize].fields.iter().all(|(_, t)| is_read_only(ir, t, seen))
        }
        IrType::Enum(id) => {
            seen.push(ty.clone());
            let variants = &ir.enums[id.0 as usize].variants;
            variants.iter().flat_map(|v| &v.fields).all(|t| is_read_only(ir, t, seen))
        }
        _ => false,
    }
}

/// Types `Mover` can relocate, optionally with `Vec`s inside. Recursive types are excluded.
pub(crate) fn is_movable(ir: &IrModule, ty: &IrType, vecs: bool) -> bool {
    fn go(ir: &IrModule, ty: &IrType, vecs: bool, open: &mut Vec<IrType>) -> bool {
        if is_scalar(ty) || is_decimal_box(ty) {
            return true;
        }
        match ty {
            IrType::String | IrType::DynamicMoney => true,
            IrType::Option(t) => go(ir, t, vecs, open),
            IrType::Vec(t) => vecs && go(ir, t, vecs, open),
            IrType::Result(ok, err) => go(ir, ok, vecs, open) && is_scalar(err),
            IrType::Tuple(ts) => ts.iter().all(|t| go(ir, t, vecs, open)),
            IrType::Struct(id) => {
                if open.contains(ty) {
                    return false;
                }
                open.push(ty.clone());
                let fields = &ir.structs[id.0 as usize].fields;
                let ok = fields.iter().all(|(_, t)| go(ir, t, vecs, open));
                open.pop();
                ok
            }
            IrType::Enum(id) => {
                let variants = &ir.enums[id.0 as usize].variants;
                variants.iter().flat_map(|v| &v.fields).all(is_scalar)
            }
            _ => false,
        }
    }
    go(ir, ty, vecs, &mut Vec::new())
}

/// `region_reset(new_top: i32)`: clears `[new_top, heap)` and lowers the heap to `new_top`.
pub(crate) fn build_region_reset(m: &mut WasmModule, rt: &RuntimeFuncs) {
    let mut b = FuncBody::new();
    let p = 1 + b.add_local(ValType::I32);
    let end = 1 + b.add_local(ValType::I32);
    b.local_get(0);
    b.local_set(p);
    b.global_get(rt.heap_global);
    b.local_set(end);
    b.block(BlockType::Empty);
    b.loop_(BlockType::Empty);
    b.local_get(p);
    b.local_get(end);
    b.i32_ge_u();
    b.br_if(1);
    b.local_get(p);
    b.i64_const(0);
    b.i64_store(3, 0);
    b.local_get(p);
    b.i32_const(8);
    b.i32_add();
    b.local_set(p);
    b.br(0);
    b.end();
    b.end();
    b.local_get(0);
    b.global_set(rt.heap_global);
    m.set_func_body(rt.region_reset, b);
}

/// Locals shared by the relocation code of one helper.
struct Mover<'a> {
    ir: &'a IrModule,
    rt: &'a RuntimeFuncs,
    /// Parameter count of the helper: WASM locals are numbered after the parameters.
    params: u32,
    mark: u32,
    /// Always copy mutable blocks, even those below the mark, instead of updating them in place.
    copy_all: bool,
    /// Distance between where a copy is built and where it ends up.
    delta: u32,
}

/// `move_result(value, mark) -> value`. Copies what the result reaches above `mark` to the top of
/// the heap, with pointers already adjusted to the final place, then slides the copy to `mark`.
fn build_move_result(ir: &IrModule, rt: &RuntimeFuncs, ty: &IrType) -> FuncBody {
    let mut b = FuncBody::new();
    let top = 2 + b.add_local(ValType::I32);
    let delta = 2 + b.add_local(ValType::I32);
    let size = 2 + b.add_local(ValType::I32);
    let mv = Mover { ir, rt, params: 2, mark: 1, copy_all: false, delta };

    b.global_get(rt.heap_global);
    b.local_tee(top);
    b.local_get(1);
    b.i32_sub();
    b.local_set(delta);
    mv.value(&mut b, 0, ty);

    b.global_get(rt.heap_global);
    b.local_get(top);
    b.i32_sub();
    b.local_set(size);
    b.local_get(1);
    b.local_get(top);
    b.local_get(size);
    b.call(rt.mem_copy); // forward copy, destination below source
    b.local_get(1);
    b.local_get(size);
    b.i32_add();
    b.call(rt.region_reset);
    b.local_get(0);
    b
}

/// `move(value, mark, delta) -> value`: copies what a loop local reaches above `mark` to the top
/// of the heap, with pointers already lowered by `delta` (VELO-SPEC-045). Structures and
/// collections are always copied whole, so a block reached twice is never adjusted twice.
pub(crate) fn build_move_value(ir: &IrModule, rt: &RuntimeFuncs, ty: &IrType) -> FuncBody {
    let mut b = FuncBody::new();
    let mv = Mover { ir, rt, params: 3, mark: 1, copy_all: true, delta: 2 };
    mv.value(&mut b, 0, ty);
    b.local_get(0);
    b
}

impl Mover<'_> {
    /// Pushes "local `p` points into the region".
    fn in_region(&self, b: &mut FuncBody, p: u32) {
        b.local_get(p);
        b.local_get(self.mark);
        b.i32_ge_u();
    }

    /// Relocates the value held in local `v`.
    fn value(&self, b: &mut FuncBody, v: u32, ty: &IrType) {
        if is_scalar(ty) {
            return;
        }
        if ty.is_aggregate() {
            // A moved-in aggregate may be returned after the callee stored new pointers in it, so
            // its fields are relocated in place even when the block itself is below the mark.
            let (size, _) = wasm_type_layout(self.ir, ty);
            let block = self.params + b.add_local(ValType::I32);
            b.local_get(v);
            b.local_set(block);
            if self.copy_all {
                self.clone_block(b, v, block, size as i32);
            } else {
                self.in_region(b, v);
                b.if_(BlockType::Empty);
                self.clone_block(b, v, block, size as i32);
                b.end();
            }
            self.fields(b, block, 0, ty);
            return;
        }
        match ty {
            IrType::String => {
                let p = self.params + b.add_local(ValType::I32);
                let len = self.params + b.add_local(ValType::I32);
                b.local_get(v);
                b.i32_wrap_i64();
                b.local_set(p);
                b.local_get(v);
                b.i64_const(32);
                b.i64_shr_u();
                b.i32_wrap_i64();
                b.local_set(len);
                // It may start before the mark and reach the region: a buffer grows in place, and
                // a text can keep the memory of one.
                b.local_get(p);
                b.local_get(len);
                b.i32_add();
                b.local_get(self.mark);
                b.i32_gt_u();
                b.if_(BlockType::Empty);
                b.local_get(p);
                b.local_get(len);
                b.call(self.rt.mem_clone);
                b.local_get(self.delta);
                b.i32_sub();
                b.i64_extend_i32_u();
                b.local_get(v);
                b.i64_const(32);
                b.i64_shr_u();
                b.i64_const(32);
                b.i64_shl();
                b.i64_or();
                b.local_set(v);
                b.end();
            }
            IrType::Vec(elem) => self.vec(b, v, elem),
            IrType::Result(ok, _) => {
                let block = self.params + b.add_local(ValType::I32);
                self.in_region(b, v);
                b.if_(BlockType::Empty);
                self.clone_block(b, v, block, 16);
                if !is_scalar(ok) {
                    b.local_get(block);
                    b.i32_load(2, 0);
                    b.i32_eqz();
                    b.if_(BlockType::Empty);
                    self.stored(b, block, 8, ok, ir_to_valtype(ok));
                    b.end();
                }
                b.end();
            }
            _ => {
                debug_assert!(is_decimal_box(ty));
                let block = self.params + b.add_local(ValType::I32);
                self.in_region(b, v);
                b.if_(BlockType::Empty);
                self.clone_block(b, v, block, 24);
                b.end();
            }
        }
    }

    /// Copies the header, the whole buffer and what the elements reach.
    fn vec(&self, b: &mut FuncBody, v: u32, elem: &IrType) {
        let (size, _) = wasm_type_layout(self.ir, elem);
        let [header, data, next, end] =
            [0; 4].map(|_| self.params + b.add_local(ValType::I32));
        self.clone_block(b, v, header, 16);
        b.local_get(header);
        b.i32_load(2, 0);
        b.local_get(header);
        b.i32_load(2, 8);
        b.i32_const(size as i32);
        b.i32_mul();
        b.call(self.rt.mem_clone);
        b.local_set(data);
        b.local_get(header);
        b.local_get(data);
        b.local_get(self.delta);
        b.i32_sub();
        b.i32_store(2, 0);
        if is_scalar(elem) {
            return;
        }
        b.local_get(data);
        b.local_tee(next);
        b.local_get(header);
        b.i32_load(2, 4);
        b.i32_const(size as i32);
        b.i32_mul();
        b.i32_add();
        b.local_set(end);
        b.block(BlockType::Empty);
        b.loop_(BlockType::Empty);
        b.local_get(next);
        b.local_get(end);
        b.i32_ge_u();
        b.br_if(1);
        self.fields(b, next, 0, elem);
        b.local_get(next);
        b.i32_const(size as i32);
        b.i32_add();
        b.local_set(next);
        b.br(0);
        b.end();
        b.end();
    }

    /// `block = clone(v, size)`; `v` becomes the final address of the clone.
    fn clone_block(&self, b: &mut FuncBody, v: u32, block: u32, size: i32) {
        b.local_get(v);
        b.i32_const(size);
        b.call(self.rt.mem_clone);
        b.local_tee(block);
        b.local_get(self.delta);
        b.i32_sub();
        b.local_set(v);
    }

    /// Relocates a non-inline value stored at `base + off`.
    fn stored(&self, b: &mut FuncBody, base: u32, off: u32, ty: &IrType, vt: ValType) {
        let v = self.params + b.add_local(vt);
        b.local_get(base);
        match vt {
            ValType::I64 => b.i64_load(3, off),
            _ => b.i32_load(2, off),
        }
        b.local_set(v);
        self.value(b, v, ty);
        b.local_get(base);
        b.local_get(v);
        match vt {
            ValType::I64 => b.i64_store(3, off),
            _ => b.i32_store(2, off),
        }
    }

    /// Relocates the pointers inside an inline aggregate at `base + off`.
    fn fields(&self, b: &mut FuncBody, base: u32, off: u32, ty: &IrType) {
        if is_scalar(ty) {
            return;
        }
        match ty {
            IrType::Struct(_) | IrType::Tuple(_) => {
                let n = match ty {
                    IrType::Struct(id) => self.ir.structs[id.0 as usize].fields.len(),
                    IrType::Tuple(ts) => ts.len(),
                    _ => unreachable!(),
                };
                for i in 0..n {
                    let (foff, fty) = wasm_field_offset(self.ir, ty, i as u32);
                    self.fields(b, base, off + foff, &fty);
                }
            }
            IrType::Option(inner) => {
                if is_scalar(inner) {
                    return;
                }
                b.local_get(base);
                b.i32_load(2, off);
                b.if_(BlockType::Empty);
                self.fields(b, base, off + wasm_option_payload_offset(self.ir, inner), inner);
                b.end();
            }
            IrType::DynamicMoney => {
                self.fields(b, base, off, &IrType::String);
                self.fields(b, base, off + 8, &IrType::Decimal);
            }
            IrType::Enum(_) => {} // only scalar payloads are movable
            _ => {
                let v = self.params + b.add_local(ir_to_valtype(ty));
                b.local_get(base);
                emit_wasm_load(b, ty, off);
                b.local_set(v);
                self.value(b, v, ty);
                b.local_get(base);
                b.local_get(v);
                emit_wasm_store(b, ty, off);
            }
        }
    }
}

/// Ends a region after its call: moves the result in local `dst` and releases the rest.
pub(crate) fn emit_region_end(
    b: &mut FuncBody,
    rt: &RuntimeFuncs,
    mark: u32,
    dst: u32,
    helper: Option<u32>,
) {
    b.global_get(rt.heap_global);
    b.local_get(mark);
    b.i32_ne();
    b.if_(BlockType::Empty);
    match helper {
        Some(f) => {
            b.local_get(dst);
            b.local_get(mark);
            b.call(f);
            b.local_set(dst);
        }
        None => {
            b.local_get(mark);
            b.call(rt.region_reset);
        }
    }
    b.end();
}
