//! Code generation backends for VELO (VELO-ADR-002).
//!
//! Defines the backend-independent [`CodegenBackend`] trait and implements the
//! first official compiled backend: WebAssembly Core + WASI Preview 1.

pub mod bindings;
pub mod llvm;
pub mod wasm_bin;
mod wasm_m14_runtime;
mod wasm_runtime;

pub use bindings::{emit_c_header, emit_web_bindings};
pub use llvm::LlvmIrBackend;

use std::collections::{HashMap, HashSet};
use velo_diagnostics::Diagnostic;
use velo_ir::{
    CmpOp, ExternFuncId, FuncId, InstKind, IrFunction, IrModule, IrType, Terminator, ValueId,
};
use velo_rt_abi::AbiStatus;
use velo_span::Span;
use wasm_bin::{BlockType, FuncBody, ValType, WasmModule};
use wasm_runtime::{RuntimeFuncs, StaticData, emit_runtime};

/// Target architecture / output format supported by VELO codegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Wasm32Wasi,
    LlvmNative,
}

/// Abstract backend interface isolating VELO IR from target code generation.
pub trait CodegenBackend {
    fn target(&self) -> Target;
    fn compile(&self, module: &IrModule) -> Result<Vec<u8>, Diagnostic>;
}

/// Official WebAssembly + WASI Preview 1 backend (VELO-ADR-002).
#[derive(Debug, Default, Clone, Copy)]
pub struct WasmWasiBackend;

impl CodegenBackend for WasmWasiBackend {
    fn target(&self) -> Target {
        Target::Wasm32Wasi
    }

    fn compile(&self, ir: &IrModule) -> Result<Vec<u8>, Diagnostic> {
        let mut wasm = WasmModule::new(16); // 1 MiB initial isolated sandbox linear memory
        let mut static_data = StaticData::new(&mut wasm);

        // Intern all IR module strings into static linear memory
        let mut ir_strings: Vec<(i32, i32)> = Vec::with_capacity(ir.strings.len());
        for s in &ir.strings {
            ir_strings.push(static_data.intern(&mut wasm, s.as_bytes()));
        }

        let heap_start = ((static_data.next_offset + 15) & !15).max(0x1000) as i32;

        // Register all `extern "C"` imports into WASM `"env"` namespace BEFORE any defined functions
        let mut ext_to_wasm_fn: HashMap<ExternFuncId, u32> = HashMap::new();
        for ext in &ir.extern_functions {
            let params: Vec<ValType> = ext.params.iter().map(|(_, ty)| ir_to_valtype(ty)).collect();
            let results = if ext.return_type == IrType::Unit {
                Vec::new()
            } else {
                vec![ir_to_valtype(&ext.return_type)]
            };
            let widx = wasm.add_import_func("env", &ext.link_name, params, results);
            ext_to_wasm_fn.insert(ext.id, widx);
        }

        let rt = emit_runtime(&mut wasm, &static_data, heap_start);

        // Reserve all user IR functions
        let mut ir_to_wasm_fn: HashMap<FuncId, u32> = HashMap::new();
        for func in &ir.functions {
            let params: Vec<ValType> = func.params.iter().map(|(_, ty)| ir_to_valtype(ty)).collect();
            let results = if func.extern_abi.is_some() && func.return_type == IrType::Unit {
                Vec::new()
            } else {
                vec![ir_to_valtype(&func.return_type)]
            };
            let widx = wasm.reserve_func(params, results);
            ir_to_wasm_fn.insert(func.id, widx);
        }

        // Reserve WASI `_start () -> ()` entry wrapper
        let start_fn = wasm.reserve_func(vec![], vec![]);

        // Pre-register indirect call table slots and type indices for closures / first-class fns
        let mut fn_table_slots: HashMap<FuncId, u32> = HashMap::new();
        let mut indirect_types: HashMap<(Vec<ValType>, Vec<ValType>), u32> = HashMap::new();
        for func in &ir.functions {
            let mut val_tys: HashMap<ValueId, IrType> = HashMap::new();
            for bb in &func.blocks {
                for inst in &bb.instructions {
                    val_tys.insert(inst.result, inst.ty.clone());
                }
            }
            for bb in &func.blocks {
                for inst in &bb.instructions {
                    match &inst.kind {
                        InstKind::MakeClosure { func: target, .. } => {
                            let widx = ir_to_wasm_fn[target];
                            let slot = wasm.add_table_func(widx);
                            fn_table_slots.insert(*target, slot);
                        }
                        InstKind::CallIndirect { callee, .. } => {
                            if let Some((params, ret_ty)) =
                                val_tys.get(callee).and_then(peel_fn_sig)
                            {
                                let mut wparams = Vec::with_capacity(1 + params.len());
                                wparams.push(ValType::I32);
                                wparams.extend(params.iter().map(ir_to_valtype));
                                let wresults = vec![ir_to_valtype(ret_ty)];
                                let type_idx = wasm.intern_type(wparams.clone(), wresults.clone());
                                indirect_types.insert((wparams, wresults), type_idx);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // Emit all user IR functions
        for func in &ir.functions {
            let widx = ir_to_wasm_fn[&func.id];
            let body = compile_function(
                ir,
                func,
                &rt,
                &ir_to_wasm_fn,
                &ext_to_wasm_fn,
                &fn_table_slots,
                &indirect_types,
                &ir_strings,
            )?;
            wasm.set_func_body(widx, body);
        }

        // Emit `_start` invoking `main` and checking Result exit status
        {
            let mut b = FuncBody::new();
            if let Some(entry_id) = ir.entry {
                let entry_func = &ir.functions[entry_id.0 as usize];
                let wasm_main = ir_to_wasm_fn[&entry_id];
                b.call(wasm_main);
                match &entry_func.return_type {
                    IrType::Result(_, _) => {
                        let res = b.add_local(ValType::I32);
                        b.local_set(res);
                        b.local_get(res);
                        b.i32_load(2, 0);
                        b.if_(BlockType::Empty);
                        b.local_get(res);
                        b.i32_load(2, 4);
                        b.call(rt.trap);
                        b.end();
                    }
                    IrType::Unit if entry_func.extern_abi.is_some() => {}
                    _ => {
                        b.drop_();
                    }
                }
            }
            wasm.set_func_body(start_fn, b);
        }

        wasm.export_memory("memory", 0);
        wasm.export_func("_start", start_fn);
        wasm.export_func("__velo_alloc", rt.alloc);
        for func in &ir.functions {
            if (func.is_pub || func.extern_abi.is_some()) && func.export_name() != "_start" {
                wasm.export_func(func.export_name(), ir_to_wasm_fn[&func.id]);
            }
        }
        Ok(wasm.finish())
    }
}

fn peel_fn_sig(ty: &IrType) -> Option<(&[IrType], &IrType)> {
    match ty {
        IrType::Fn {
            params,
            return_type,
        } => Some((params.as_slice(), return_type.as_ref())),
        IrType::Ref { inner, .. } => peel_fn_sig(inner),
        _ => None,
    }
}

fn ir_to_valtype(ty: &IrType) -> ValType {
    match ty {
        IrType::Unit
        | IrType::Bool
        | IrType::Decimal
        | IrType::DecimalFixed { .. }
        | IrType::Money(_)
        | IrType::DynamicMoney
        | IrType::Rate { .. }
        | IrType::RoundingMode
        | IrType::DecimalError
        | IrType::Error
        | IrType::Result(_, _)
        | IrType::Option(_)
        | IrType::Vec(_)
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr
        | IrType::Struct(_)
        | IrType::Enum(_)
        | IrType::Tuple(_) => ValType::I32,
        IrType::I64 | IrType::String | IrType::Slice(_) | IrType::Fn { .. } => ValType::I64,
        IrType::F64 => ValType::F64,
        IrType::Ref { inner, .. } => ir_to_valtype(inner),
    }
}

fn align_up(offset: u32, align: u32) -> u32 {
    if align <= 1 {
        offset
    } else {
        (offset + align - 1) & !(align - 1)
    }
}

/// Deterministic inline flat layout `(size_bytes, align_bytes)` in WASM linear memory.
pub(crate) fn wasm_type_layout(module: &IrModule, ty: &IrType) -> (u32, u32) {
    match ty {
        IrType::Unit
        | IrType::Bool
        | IrType::Decimal
        | IrType::DecimalFixed { .. }
        | IrType::Money(_)
        | IrType::Rate { .. }
        | IrType::RoundingMode
        | IrType::DecimalError
        | IrType::Error
        | IrType::Result(_, _)
        | IrType::Vec(_)
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr => (4, 4),
        IrType::DynamicMoney => (16, 8),
        IrType::I64 | IrType::F64 | IrType::String | IrType::Slice(_) | IrType::Fn { .. } => (8, 8),
        IrType::Ref { inner, .. } => {
            if inner.is_aggregate() {
                (4, 4)
            } else {
                wasm_type_layout(module, inner)
            }
        }
        IrType::Struct(sid) => {
            let Some(def) = module.structs.get(sid.0 as usize) else {
                return (4, 4);
            };
            let mut off = 0u32;
            let mut max_align = 4u32;
            for (_, fty) in &def.fields {
                let (sz, al) = wasm_type_layout(module, fty);
                off = align_up(off, al);
                off += sz;
                max_align = max_align.max(al);
            }
            let total = align_up(off, max_align).max(4);
            (total, max_align)
        }
        IrType::Tuple(elems) => {
            let mut off = 0u32;
            let mut max_align = 4u32;
            for fty in elems {
                let (sz, al) = wasm_type_layout(module, fty);
                off = align_up(off, al);
                off += sz;
                max_align = max_align.max(al);
            }
            let total = align_up(off, max_align).max(4);
            (total, max_align)
        }
        IrType::Option(inner) => {
            let (isz, ial) = wasm_type_layout(module, inner);
            let max_al = ial.max(4);
            let payload_off = align_up(4, ial);
            let total = align_up(payload_off + isz, max_al).max(4);
            (total, max_al)
        }
        IrType::Enum(eid) => {
            let Some(def) = module.enums.get(eid.0 as usize) else {
                return (4, 4);
            };
            let mut max_end = 4u32;
            let mut max_align = 4u32;
            for v in &def.variants {
                let mut off = 4u32;
                for fty in &v.fields {
                    let (sz, al) = wasm_type_layout(module, fty);
                    off = align_up(off, al) + sz;
                    max_align = max_align.max(al);
                }
                max_end = max_end.max(off);
            }
            (align_up(max_end, max_align).max(4), max_align)
        }
    }
}

fn wasm_option_payload_offset(module: &IrModule, inner: &IrType) -> u32 {
    let (_, ial) = wasm_type_layout(module, inner);
    align_up(4, ial)
}

fn wasm_enum_field_offset(
    module: &IrModule,
    enum_ty: &IrType,
    variant: u32,
    field_index: u32,
) -> (u32, IrType) {
    let deref = match enum_ty {
        IrType::Ref { inner, .. } => inner.as_ref(),
        other => other,
    };
    let IrType::Enum(eid) = deref else {
        return (4, IrType::Unit);
    };
    let mut off = 4u32;
    for (i, fty) in module.enums[eid.0 as usize].variants[variant as usize]
        .fields
        .iter()
        .enumerate()
    {
        let (sz, al) = wasm_type_layout(module, fty);
        off = align_up(off, al);
        if i as u32 == field_index {
            return (off, fty.clone());
        }
        off += sz;
    }
    (4, IrType::Unit)
}

pub(crate) fn wasm_field_offset(module: &IrModule, agg_ty: &IrType, field_index: u32) -> (u32, IrType) {
    let base = match agg_ty {
        IrType::Ref { inner, .. } => inner.as_ref(),
        other => other,
    };
    let field_types: Vec<IrType> = match base {
        IrType::Struct(sid) => module.structs[sid.0 as usize]
            .fields
            .iter()
            .map(|(_, t)| t.clone())
            .collect(),
        IrType::Tuple(elems) => elems.clone(),
        _ => return (0, IrType::Unit),
    };
    let mut off = 0u32;
    for (i, fty) in field_types.into_iter().enumerate() {
        let (sz, al) = wasm_type_layout(module, &fty);
        off = align_up(off, al);
        if i as u32 == field_index {
            return (off, fty);
        }
        off += sz;
    }
    (0, IrType::Unit)
}

fn wasm_path_offset(module: &IrModule, root_ty: &IrType, path: &[u32]) -> (u32, IrType) {
    let mut total_off = 0u32;
    let mut cur_ty = match root_ty {
        IrType::Ref { inner, .. } => inner.as_ref().clone(),
        other => other.clone(),
    };
    for &idx in path {
        let (off, next_ty) = wasm_field_offset(module, &cur_ty, idx);
        total_off += off;
        cur_ty = next_ty;
    }
    (total_off, cur_ty)
}

#[allow(clippy::too_many_arguments)]
fn compile_function(
    module: &IrModule,
    func: &IrFunction,
    rt: &RuntimeFuncs,
    fn_map: &HashMap<FuncId, u32>,
    ext_map: &HashMap<ExternFuncId, u32>,
    fn_table_slots: &HashMap<FuncId, u32>,
    indirect_types: &HashMap<(Vec<ValType>, Vec<ValType>), u32>,
    strings: &[(i32, i32)],
) -> Result<FuncBody, Diagnostic> {
    let mut b = FuncBody::new();
    let param_count = func.params.len() as u32;

    // Allocate WASM locals for all IR locals
    let mut local_slots: Vec<u32> = Vec::with_capacity(func.locals.len());
    for loc in &func.locals {
        let slot = param_count + b.add_local(ir_to_valtype(&loc.ty));
        local_slots.push(slot);
    }

    // Allocate WASM locals for all SSA ValueIds across all blocks and track proven non-zero ints
    let mut val_slots: HashMap<ValueId, (u32, IrType)> = HashMap::new();
    let mut nonzero_ints: HashSet<ValueId> = HashSet::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            let slot = param_count + b.add_local(ir_to_valtype(&inst.ty));
            val_slots.insert(inst.result, (slot, inst.ty.clone()));
            if let InstKind::ConstInt(v) = inst.kind
                && v != 0
            {
                nonzero_ints.insert(inst.result);
            }
        }
    }

    let tmp_ptr = param_count + b.add_local(ValType::I32);
    let tmp_ptr2 = param_count + b.add_local(ValType::I32);

    let is_void_extern = func.extern_abi.is_some() && func.return_type == IrType::Unit;

    let ctx = EmitCtx {
        module,
        func,
        rt,
        fn_map,
        ext_map,
        fn_table_slots,
        indirect_types,
        strings,
        local_slots: &local_slots,
        val_slots: &val_slots,
        nonzero_ints: &nonzero_ints,
        tmp_ptr,
        tmp_ptr2,
    };

    if func.blocks.len() == 1 {
        let bb = &func.blocks[0];
        for inst in &bb.instructions {
            emit_inst(&mut b, inst, &ctx)?;
        }
        match &bb.terminator {
            Some(Terminator::Return(v)) => {
                if !is_void_extern {
                    let (slot, _) = &val_slots[v];
                    b.local_get(*slot);
                }
                b.return_();
            }
            Some(Terminator::Trap(status)) => {
                b.i32_const(*status as i32);
                b.call(rt.trap);
                b.unreachable();
            }
            _ => {
                return Err(Diagnostic::error(
                    "E0902",
                    format!("single-block function `{}` ended with branch/jump", func.name),
                    Span::DUMMY,
                ));
            }
        }
        return Ok(b);
    }

    // Multi-block CFG -> structured WASM state machine dispatcher:
    // pc = 0; loop { block_n { ... block_0 { br_table 0..n (pc) } <bb0> } <bb1> ... }
    let pc = param_count + b.add_local(ValType::I32);
    b.i32_const(0);
    b.local_set(pc);

    let n = func.blocks.len();
    b.loop_(BlockType::Empty); // outer dispatch loop
    for _ in 0..n {
        b.block(BlockType::Empty);
    }
    b.local_get(pc);
    let targets: Vec<u32> = (0..n as u32).collect();
    b.br_table(&targets, 0);

    for (idx, bb) in func.blocks.iter().enumerate() {
        b.end(); // closes block for bb_{idx}
        for inst in &bb.instructions {
            emit_inst(&mut b, inst, &ctx)?;
        }
        // Depth to jump back to outer dispatch loop from handler idx:
        // There are (n - 1 - idx) outer blocks still open, plus the loop itself -> depth = (n - 1 - idx)
        let loop_depth = (n - 1 - idx) as u32;
        match &bb.terminator {
            Some(Terminator::Return(v)) => {
                if !is_void_extern {
                    let (slot, _) = &val_slots[v];
                    b.local_get(*slot);
                }
                b.return_();
            }
            Some(Terminator::Jump(target)) => {
                b.i32_const(target.0 as i32);
                b.local_set(pc);
                b.br(loop_depth);
            }
            Some(Terminator::Branch {
                cond,
                then_bb,
                else_bb,
            }) => {
                let (c_slot, _) = &val_slots[cond];
                b.i32_const(then_bb.0 as i32);
                b.i32_const(else_bb.0 as i32);
                b.local_get(*c_slot);
                b.select();
                b.local_set(pc);
                b.br(loop_depth);
            }
            Some(Terminator::Trap(status)) => {
                b.i32_const(*status as i32);
                b.call(rt.trap);
                b.unreachable();
            }
            None => {
                b.unreachable();
            }
        }
    }
    b.end(); // close dispatch loop
    b.unreachable();
    Ok(b)
}

struct EmitCtx<'a> {
    module: &'a IrModule,
    func: &'a IrFunction,
    rt: &'a RuntimeFuncs,
    fn_map: &'a HashMap<FuncId, u32>,
    ext_map: &'a HashMap<ExternFuncId, u32>,
    fn_table_slots: &'a HashMap<FuncId, u32>,
    indirect_types: &'a HashMap<(Vec<ValType>, Vec<ValType>), u32>,
    strings: &'a [(i32, i32)],
    local_slots: &'a [u32],
    val_slots: &'a HashMap<ValueId, (u32, IrType)>,
    nonzero_ints: &'a HashSet<ValueId>,
    tmp_ptr: u32,
    tmp_ptr2: u32,
}

fn emit_inst(
    b: &mut FuncBody,
    inst: &velo_ir::Instruction,
    ctx: &EmitCtx<'_>,
) -> Result<(), Diagnostic> {
    let rt = ctx.rt;
    let fn_map = ctx.fn_map;
    let strings = ctx.strings;
    let local_slots = ctx.local_slots;
    let val_slots = ctx.val_slots;
    let nonzero_ints = ctx.nonzero_ints;
    let dst = val_slots[&inst.result].0;
    let get = |v: ValueId| val_slots[&v].0;

    match &inst.kind {
        InstKind::ConstUnit => {
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::ConstBool(v) => {
            b.i32_const(if *v { 1 } else { 0 });
            b.local_set(dst);
        }
        InstKind::ConstInt(v) => {
            b.i64_const(*v);
            b.local_set(dst);
        }
        InstKind::ConstDecimal(d) => {
            let (neg, mag, scale) = d.into_sign_magnitude();
            b.i64_const(mag as u64 as i64);
            b.i64_const((mag >> 64) as u64 as i64);
            b.i32_const(scale as i32);
            b.i32_const(if neg { 1 } else { 0 });
            b.call(rt.dec_new);
            b.local_set(dst);
        }
        InstKind::ConstFloat64(bits) => {
            b.f64_const(*bits);
            b.local_set(dst);
        }
        InstKind::ConstString(sid) => {
            let (ptr, len) = strings[sid.0 as usize];
            let packed = ((len as u64) << 32) | (ptr as u32 as u64);
            b.i64_const(packed as i64);
            b.local_set(dst);
        }
        InstKind::ConstRoundingMode(mode) => {
            b.i32_const(*mode as i32);
            b.local_set(dst);
        }
        InstKind::ConstError(code) => {
            b.i32_const(*code);
            b.local_set(dst);
        }
        InstKind::ParamGet(idx) => {
            b.local_get(*idx);
            b.local_set(dst);
        }
        InstKind::LocalGet(lid) => {
            let loc_ty = &ctx.func.locals[lid.0 as usize].ty;
            b.local_get(local_slots[lid.0 as usize]);
            if loc_ty.is_aggregate() {
                // Value semantics: clone flat inline bytes so mutations never alias copies!
                let (sz, _) = wasm_type_layout(ctx.module, loc_ty);
                b.i32_const(sz as i32);
                b.call(rt.mem_clone);
            }
            b.local_set(dst);
        }
        InstKind::Borrow { local, .. } => {
            // Borrow passes exact linear-memory pointer without cloning (enables `&mut self`!)
            b.local_get(local_slots[local.0 as usize]);
            b.local_set(dst);
        }
        InstKind::Deref(v) => {
            let (vslot, _) = &val_slots[v];
            if inst.ty.is_aggregate() {
                let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
                b.local_get(*vslot);
                b.i32_const(sz as i32);
                b.call(rt.mem_clone);
                b.local_set(dst);
            } else {
                b.local_get(*vslot);
                b.local_set(dst);
            }
        }
        InstKind::BorrowField { local, path, .. } => {
            let root_ty = &ctx.func.locals[local.0 as usize].ty;
            let (off, leaf_ty) = wasm_path_offset(ctx.module, root_ty, path);
            b.local_get(local_slots[local.0 as usize]);
            if leaf_ty.is_aggregate() {
                if off > 0 {
                    b.i32_const(off as i32);
                    b.i32_add();
                }
            } else {
                match ir_to_valtype(&leaf_ty) {
                    ValType::I32 => b.i32_load(2, off),
                    ValType::I64 => b.i64_load(3, off),
                    ValType::F64 => b.f64_load(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }
        InstKind::LocalSet(lid, val) => {
            b.local_get(get(*val));
            b.local_set(local_slots[lid.0 as usize]);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::StructNew { fields, .. } | InstKind::TupleNew(fields) => {
            let (total_sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            b.i32_const(total_sz as i32);
            b.call(rt.alloc);
            b.local_set(ctx.tmp_ptr);
            for (idx, fv) in fields.iter().enumerate() {
                let (off, fty) = wasm_field_offset(ctx.module, &inst.ty, idx as u32);
                if fty.is_aggregate() {
                    let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                    b.local_get(ctx.tmp_ptr);
                    if off > 0 {
                        b.i32_const(off as i32);
                        b.i32_add();
                    }
                    b.local_get(get(*fv));
                    b.i32_const(fsz as i32);
                    b.call(rt.mem_copy);
                } else {
                    b.local_get(ctx.tmp_ptr);
                    b.local_get(get(*fv));
                    match ir_to_valtype(&fty) {
                        ValType::I32 => b.i32_store(2, off),
                        ValType::I64 => b.i64_store(3, off),
                        ValType::F64 => b.f64_store(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                    }
                }
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::FieldGet { base, field_index } => {
            let (base_slot, base_ty) = &val_slots[base];
            let (off, fty) = wasm_field_offset(ctx.module, base_ty, *field_index);
            if fty.is_aggregate() {
                let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                b.local_get(*base_slot);
                if off > 0 {
                    b.i32_const(off as i32);
                    b.i32_add();
                }
                b.i32_const(fsz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(*base_slot);
                match ir_to_valtype(&fty) {
                    ValType::I32 => b.i32_load(2, off),
                    ValType::I64 => b.i64_load(3, off),
                    ValType::F64 => b.f64_load(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }
        InstKind::FieldSet { local, path, value } => {
            let root_ty = &ctx.func.locals[local.0 as usize].ty;
            let (off, leaf_ty) = wasm_path_offset(ctx.module, root_ty, path);
            if leaf_ty.is_aggregate() {
                let (fsz, _) = wasm_type_layout(ctx.module, &leaf_ty);
                b.local_get(local_slots[local.0 as usize]);
                if off > 0 {
                    b.i32_const(off as i32);
                    b.i32_add();
                }
                b.local_get(get(*value));
                b.i32_const(fsz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(local_slots[local.0 as usize]);
                b.local_get(get(*value));
                match ir_to_valtype(&leaf_ty) {
                    ValType::I32 => b.i32_store(2, off),
                    ValType::I64 => b.i64_store(3, off),
                    ValType::F64 => b.f64_store(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.i32_const(0);
            b.local_set(dst);
        }

        // Integer ops
        InstKind::IntAdd(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_add();
            b.local_set(dst);
        }
        InstKind::IntSub(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_sub();
            b.local_set(dst);
        }
        InstKind::IntMul(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_mul();
            b.local_set(dst);
        }
        InstKind::IntDiv(l, r) => {
            if !nonzero_ints.contains(r) {
                b.local_get(get(*r));
                b.i64_eqz();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::DivisionByZero as i32);
                b.call(rt.trap);
                b.end();
            }
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_div_s();
            b.local_set(dst);
        }
        InstKind::IntRem(l, r) => {
            if !nonzero_ints.contains(r) {
                b.local_get(get(*r));
                b.i64_eqz();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::DivisionByZero as i32);
                b.call(rt.trap);
                b.end();
            }
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_rem_s();
            b.local_set(dst);
        }
        InstKind::IntNeg(v) => {
            b.i64_const(0);
            b.local_get(get(*v));
            b.i64_sub();
            b.local_set(dst);
        }
        InstKind::IntCmp(op, l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            match op {
                CmpOp::Eq => b.i64_eq(),
                CmpOp::Ne => b.i64_ne(),
                CmpOp::Lt => b.i64_lt_s(),
                CmpOp::Le => b.i64_le_s(),
                CmpOp::Gt => b.i64_gt_s(),
                CmpOp::Ge => b.i64_ge_s(),
            }
            b.local_set(dst);
        }

        // Exact Decimal128 ops (ZERO floats!)
        InstKind::DecAdd(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i32_const(0);
            b.call(rt.dec_add_sub);
            b.local_set(dst);
        }
        InstKind::DecSub(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i32_const(1);
            b.call(rt.dec_add_sub);
            b.local_set(dst);
        }
        InstKind::DecMul(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.call(rt.dec_mul);
            b.local_set(dst);
        }
        InstKind::DecDivExact(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.call(rt.dec_div_exact);
            b.local_set(dst);
        }
        InstKind::DecDivRound {
            lhs,
            rhs,
            scale,
            mode,
        } => {
            b.local_get(get(*lhs));
            b.local_get(get(*rhs));
            b.local_get(get(*scale));
            b.i32_wrap_i64();
            b.local_get(get(*mode));
            b.call(rt.dec_div_round);
            b.local_set(dst);
        }
        InstKind::DecRound { val, scale, mode } => {
            b.local_get(get(*val));
            b.local_get(get(*scale));
            b.i32_wrap_i64();
            b.local_get(get(*mode));
            b.call(rt.dec_round);
            b.local_set(dst);
        }
        InstKind::DecNeg(v) => {
            b.local_get(get(*v));
            b.call(rt.dec_neg);
            b.local_set(dst);
        }
        InstKind::DecCmp(op, l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.call(rt.dec_cmp);
            b.i32_const(0);
            match op {
                CmpOp::Eq => b.i32_eq(),
                CmpOp::Ne => b.i32_ne(),
                CmpOp::Lt => b.i32_lt_s(),
                CmpOp::Le => b.i32_le_s(),
                CmpOp::Gt => b.i32_gt_s(),
                CmpOp::Ge => b.i32_ge_s(),
            }
            b.local_set(dst);
        }
        InstKind::DecFromI64(v) => {
            b.local_get(get(*v));
            b.call(rt.dec_from_i64);
            b.local_set(dst);
        }

        // Explicit Float64 ops
        InstKind::FloatAdd(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.f64_add();
            b.local_set(dst);
        }
        InstKind::FloatSub(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.f64_sub();
            b.local_set(dst);
        }
        InstKind::FloatMul(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.f64_mul();
            b.local_set(dst);
        }
        InstKind::FloatDiv(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.f64_div();
            b.local_set(dst);
        }
        InstKind::FloatNeg(v) => {
            b.local_get(get(*v));
            b.f64_neg();
            b.local_set(dst);
        }
        InstKind::FloatCmp(op, l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            match op {
                CmpOp::Eq => b.f64_eq(),
                CmpOp::Ne => b.f64_ne(),
                CmpOp::Lt => b.f64_lt(),
                CmpOp::Le => b.f64_le(),
                CmpOp::Gt => b.f64_gt(),
                CmpOp::Ge => b.f64_ge(),
            }
            b.local_set(dst);
        }

        // Bool ops
        InstKind::BoolNot(v) => {
            b.local_get(get(*v));
            b.i32_eqz();
            b.local_set(dst);
        }
        InstKind::BoolEq(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i32_eq();
            b.local_set(dst);
        }
        InstKind::BoolNe(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i32_ne();
            b.local_set(dst);
        }
        InstKind::StrEq(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.call(rt.str_eq);
            b.local_set(dst);
        }
        InstKind::StrConcat(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.call(rt.str_concat);
            b.local_set(dst);
        }
        InstKind::StrLen(s) => {
            b.local_get(get(*s));
            b.i64_const(32);
            b.i64_shr_u();
            b.local_set(dst);
        }
        InstKind::StrContains(h, n) => {
            b.local_get(get(*h));
            b.local_get(get(*n));
            b.call(rt.str_contains);
            b.local_set(dst);
        }
        InstKind::StrTrim(s) => {
            b.local_get(get(*s));
            b.call(rt.str_trim);
            b.local_set(dst);
        }
        InstKind::StrStartsWith(h, p) => {
            b.local_get(get(*h));
            b.local_get(get(*p));
            b.call(rt.str_starts_with);
            b.local_set(dst);
        }
        InstKind::StrEndsWith(h, s) => {
            b.local_get(get(*h));
            b.local_get(get(*s));
            b.call(rt.str_ends_with);
            b.local_set(dst);
        }
        InstKind::StrToUpper(s) => {
            b.local_get(get(*s));
            b.call(rt.str_to_upper);
            b.local_set(dst);
        }
        InstKind::StrToLower(s) => {
            b.local_get(get(*s));
            b.call(rt.str_to_lower);
            b.local_set(dst);
        }
        InstKind::StrSplit { str_val, sep } => {
            b.local_get(get(*str_val));
            b.local_get(get(*sep));
            b.call(rt.str_split);
            b.local_set(dst);
        }
        InstKind::DecParse(s) => {
            b.local_get(get(*s));
            b.call(rt.dec_parse);
            b.local_set(dst);
        }
        InstKind::Int64Parse(s) => {
            b.local_get(get(*s));
            b.call(rt.i64_parse);
            b.local_set(dst);
        }

        // Deterministic HashMap<K, V> (VELO-SPEC-017)
        InstKind::MapNew => {
            let (k_kind, v_ty) = match &inst.ty {
                IrType::HashMap(k, v) => (k.hash_key_kind().unwrap_or(0), v.as_ref().clone()),
                _ => (0, IrType::Unit),
            };
            let (v_sz, _) = wasm_type_layout(ctx.module, &v_ty);
            b.i32_const(k_kind as i32);
            b.i32_const(v_sz as i32);
            b.call(rt.map_new);
            b.local_set(dst);
        }
        InstKind::MapLen(m) => {
            b.local_get(get(*m));
            b.i32_load(2, 20);
            b.i64_extend_i32_s();
            b.local_set(dst);
        }
        InstKind::MapInsert { map, key, value } => {
            let (k_slot, k_ty) = &val_slots[key];
            let (v_slot, v_ty) = &val_slots[value];
            b.local_get(get(*map));
            b.local_get(*k_slot);
            if ir_to_valtype(k_ty) == ValType::I32 {
                b.i64_extend_i32_u();
            }
            b.call(rt.map_insert_slot);
            b.local_set(ctx.tmp_ptr);

            if v_ty.is_aggregate() {
                let (v_sz, _) = wasm_type_layout(ctx.module, v_ty);
                b.local_get(ctx.tmp_ptr);
                b.local_get(*v_slot);
                b.i32_const(v_sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(ctx.tmp_ptr);
                b.local_get(*v_slot);
                match ir_to_valtype(v_ty) {
                    ValType::I32 => b.i32_store(2, 0),
                    ValType::I64 => b.i64_store(3, 0),
                    ValType::F64 => b.f64_store(3, 0),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::MapContainsKey { map, key } => {
            let (k_slot, k_ty) = &val_slots[key];
            b.local_get(get(*map));
            b.local_get(*k_slot);
            if ir_to_valtype(k_ty) == ValType::I32 {
                b.i64_extend_i32_u();
            }
            b.call(rt.map_find_entry);
            b.i32_const(0);
            b.i32_ge_s();
            b.local_set(dst);
        }
        InstKind::MapGet { map, key } | InstKind::MapRemove { map, key } => {
            let helper = if matches!(inst.kind, InstKind::MapGet { .. }) {
                rt.map_get_val_ptr
            } else {
                rt.map_remove_val_ptr
            };
            let inner = match &inst.ty {
                IrType::Option(v) => v.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (opt_sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            let (val_sz, _) = wasm_type_layout(ctx.module, &inner);
            let payload_off = wasm_option_payload_offset(ctx.module, &inner);
            let (k_slot, k_ty) = &val_slots[key];

            b.local_get(get(*map));
            b.local_get(*k_slot);
            if ir_to_valtype(k_ty) == ValType::I32 {
                b.i64_extend_i32_u();
            }
            b.call(helper);
            b.local_set(ctx.tmp_ptr2);

            b.i32_const(opt_sz as i32);
            b.call(rt.alloc);
            b.local_set(ctx.tmp_ptr);

            b.local_get(ctx.tmp_ptr2);
            b.i32_eqz();
            b.if_(BlockType::Empty);
            b.local_get(ctx.tmp_ptr);
            b.i32_const(0);
            b.i32_store(2, 0);
            b.else_();
            b.local_get(ctx.tmp_ptr);
            b.i32_const(1);
            b.i32_store(2, 0);
            b.local_get(ctx.tmp_ptr);
            b.i32_const(payload_off as i32);
            b.i32_add();
            b.local_get(ctx.tmp_ptr2);
            b.i32_const(val_sz as i32);
            b.call(rt.mem_copy);
            b.end();
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::MapKeys(m) => {
            let key_ty = match &inst.ty {
                IrType::Vec(k) => k.as_ref().clone(),
                _ => IrType::I64,
            };
            let (key_sz, _) = wasm_type_layout(ctx.module, &key_ty);
            b.local_get(get(*m));
            b.i32_const(key_sz as i32);
            b.call(rt.map_keys);
            b.local_set(dst);
        }
        InstKind::MapValues(m) => {
            b.local_get(get(*m));
            b.call(rt.map_values);
            b.local_set(dst);
        }

        // Structured Concurrency (`VELO-SPEC-018`) & Error codes
        InstKind::CancelTokenNew => {
            b.i32_const(4);
            b.call(rt.alloc);
            b.local_tee(ctx.tmp_ptr);
            b.i32_const(0);
            b.i32_store(2, 0);
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::CancelTokenCancel(tok) => {
            b.local_get(get(*tok));
            b.i32_const(1);
            b.i32_store(2, 0);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::CancelTokenIsCancelled(tok) => {
            b.local_get(get(*tok));
            b.i32_load(2, 0);
            b.i32_const(0);
            b.i32_ne();
            b.local_set(dst);
        }
        InstKind::TaskEffectBarrier => {
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::ErrorFromCode(v) => {
            b.local_get(get(*v));
            b.i32_wrap_i64();
            b.local_set(dst);
        }
        InstKind::ErrorCode(v) => {
            b.local_get(get(*v));
            b.i64_extend_i32_s();
            b.local_set(dst);
        }

        // Owned-Heap Vec<T> (bounds-checked -> AbiStatus::IndexOutOfBounds = 9)
        InstKind::VecNew(elems) => {
            let elem_ty = match &inst.ty {
                IrType::Vec(e) => e.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            let init_cap = elems.len().max(4) as i32;
            b.i32_const(elem_sz as i32);
            b.i32_const(init_cap);
            b.call(rt.vec_new);
            b.local_set(ctx.tmp_ptr);
            if !elems.is_empty() {
                b.local_get(ctx.tmp_ptr);
                b.i32_const(elems.len() as i32);
                b.i32_store(2, 4);
                for (i, ev) in elems.iter().enumerate() {
                    let off = (i as u32) * elem_sz;
                    if elem_ty.is_aggregate() {
                        b.local_get(ctx.tmp_ptr);
                        b.i32_load(2, 0);
                        if off > 0 {
                            b.i32_const(off as i32);
                            b.i32_add();
                        }
                        b.local_get(get(*ev));
                        b.i32_const(elem_sz as i32);
                        b.call(rt.mem_copy);
                    } else {
                        b.local_get(ctx.tmp_ptr);
                        b.i32_load(2, 0);
                        b.local_get(get(*ev));
                        match ir_to_valtype(&elem_ty) {
                            ValType::I32 => b.i32_store(2, off),
                            ValType::I64 => b.i64_store(3, off),
                            ValType::F64 => b.f64_store(3, off),
                            ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                        }
                    }
                }
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::VecLen(v) => {
            b.local_get(get(*v));
            b.i32_load(2, 4);
            b.i64_extend_i32_s();
            b.local_set(dst);
        }
        InstKind::VecPush { vec, value } => {
            let vty = &val_slots[vec].1;
            let elem_ty = match vty {
                IrType::Vec(e) => e.as_ref().clone(),
                IrType::Ref { inner, .. } => match inner.as_ref() {
                    IrType::Vec(e) => e.as_ref().clone(),
                    _ => IrType::Unit,
                },
                _ => IrType::Unit,
            };
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            // ensure capacity for len + 1
            b.local_get(get(*vec));
            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i32_const(1);
            b.i32_add();
            b.call(rt.vec_ensure_cap);

            // slot_ptr = data + len * elem_sz
            b.local_get(get(*vec));
            b.i32_load(2, 0);
            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i32_const(elem_sz as i32);
            b.i32_mul();
            b.i32_add();
            b.local_set(ctx.tmp_ptr);

            if elem_ty.is_aggregate() {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*value));
                b.i32_const(elem_sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*value));
                match ir_to_valtype(&elem_ty) {
                    ValType::I32 => b.i32_store(2, 0),
                    ValType::I64 => b.i64_store(3, 0),
                    ValType::F64 => b.f64_store(3, 0),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            // len += 1
            b.local_get(get(*vec));
            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i32_const(1);
            b.i32_add();
            b.i32_store(2, 4);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::VecGet { vec, index } => {
            b.local_get(get(*vec));
            b.local_get(get(*index));
            b.call(rt.vec_elem_ptr);
            if inst.ty.is_aggregate() {
                let (esz, _) = wasm_type_layout(ctx.module, &inst.ty);
                b.i32_const(esz as i32);
                b.call(rt.mem_clone);
            } else {
                match ir_to_valtype(&inst.ty) {
                    ValType::I32 => b.i32_load(2, 0),
                    ValType::I64 => b.i64_load(3, 0),
                    ValType::F64 => b.f64_load(3, 0),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }
        InstKind::VecSet { vec, index, value } => {
            let elem_ty = val_slots[value].1.clone();
            b.local_get(get(*vec));
            b.local_get(get(*index));
            b.call(rt.vec_elem_ptr);
            if elem_ty.is_aggregate() {
                let (esz, _) = wasm_type_layout(ctx.module, &elem_ty);
                b.local_get(get(*value));
                b.i32_const(esz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(get(*value));
                match ir_to_valtype(&elem_ty) {
                    ValType::I32 => b.i32_store(2, 0),
                    ValType::I64 => b.i64_store(3, 0),
                    ValType::F64 => b.f64_store(3, 0),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::VecPop(vec) => {
            let inner = match &inst.ty {
                IrType::Option(e) => e.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (opt_sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            let (elem_sz, _) = wasm_type_layout(ctx.module, &inner);
            let payload_off = wasm_option_payload_offset(ctx.module, &inner);

            b.i32_const(opt_sz as i32);
            b.call(rt.alloc);
            b.local_set(ctx.tmp_ptr);

            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i32_eqz();
            b.if_(BlockType::Empty);
            // Empty -> None (tag = 0)
            b.local_get(ctx.tmp_ptr);
            b.i32_const(0);
            b.i32_store(2, 0);
            b.else_();
            // Decrement len and copy/load last element into Option payload
            b.local_get(get(*vec));
            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i32_const(1);
            b.i32_sub();
            b.i32_store(2, 4);

            b.local_get(ctx.tmp_ptr);
            b.i32_const(1);
            b.i32_store(2, 0);

            if inner.is_aggregate() {
                b.local_get(ctx.tmp_ptr);
                b.i32_const(payload_off as i32);
                b.i32_add();
                b.local_get(get(*vec));
                b.i32_load(2, 0);
                b.local_get(get(*vec));
                b.i32_load(2, 4);
                b.i32_const(elem_sz as i32);
                b.i32_mul();
                b.i32_add();
                b.i32_const(elem_sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*vec));
                b.i32_load(2, 0);
                b.local_get(get(*vec));
                b.i32_load(2, 4);
                b.i32_const(elem_sz as i32);
                b.i32_mul();
                b.i32_add();
                match ir_to_valtype(&inner) {
                    ValType::I32 => {
                        b.i32_load(2, 0);
                        b.i32_store(2, payload_off);
                    }
                    ValType::I64 => {
                        b.i64_load(3, 0);
                        b.i64_store(3, payload_off);
                    }
                    ValType::F64 => {
                        b.f64_load(3, 0);
                        b.f64_store(3, payload_off);
                    }
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.end();
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }

        // Safe immutable slices `&[T]` (packed i64: low 32 = data_ptr, high 32 = len)
        InstKind::SliceFromVec { vec, start, end } => {
            let elem_ty = match &inst.ty {
                IrType::Slice(e) => e.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            b.local_get(get(*vec));
            b.i32_load(2, 4);
            b.i64_extend_i32_s();
            b.local_get(get(*start));
            b.local_get(get(*end));
            b.call(rt.slice_check_bounds);

            b.local_get(get(*vec));
            b.i32_load(2, 0);
            b.local_get(get(*start));
            b.i32_wrap_i64();
            b.i32_const(elem_sz as i32);
            b.i32_mul();
            b.i32_add();
            b.local_set(ctx.tmp_ptr);

            b.local_get(get(*end));
            b.local_get(get(*start));
            b.i64_sub();
            b.i64_const(32);
            b.i64_shl();
            b.local_get(ctx.tmp_ptr);
            b.i64_extend_i32_u();
            b.i64_or();
            b.local_set(dst);
        }
        InstKind::SliceSub { slice, start, end } => {
            let elem_ty = match &inst.ty {
                IrType::Slice(e) => e.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.local_get(get(*start));
            b.local_get(get(*end));
            b.call(rt.slice_check_bounds);

            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*start));
            b.i32_wrap_i64();
            b.i32_const(elem_sz as i32);
            b.i32_mul();
            b.i32_add();
            b.local_set(ctx.tmp_ptr);

            b.local_get(get(*end));
            b.local_get(get(*start));
            b.i64_sub();
            b.i64_const(32);
            b.i64_shl();
            b.local_get(ctx.tmp_ptr);
            b.i64_extend_i32_u();
            b.i64_or();
            b.local_set(dst);
        }
        InstKind::SliceLen(slice) => {
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.local_set(dst);
        }
        InstKind::SliceGet { slice, index } => {
            let (elem_sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_const(elem_sz as i32);
            b.local_get(get(*index));
            b.call(rt.slice_elem_ptr);
            if inst.ty.is_aggregate() {
                b.i32_const(elem_sz as i32);
                b.call(rt.mem_clone);
            } else {
                match ir_to_valtype(&inst.ty) {
                    ValType::I32 => b.i32_load(2, 0),
                    ValType::I64 => b.i64_load(3, 0),
                    ValType::F64 => b.f64_load(3, 0),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }

        // First-class functions & closures (packed i64: low 32 = env_ptr, high 32 = table_slot)
        InstKind::ClosureEnvNew { struct_id, fields } => {
            let env_ty = IrType::Struct(*struct_id);
            let (total_sz, _) = wasm_type_layout(ctx.module, &env_ty);
            b.i32_const(total_sz as i32);
            b.call(rt.alloc);
            b.local_set(ctx.tmp_ptr);
            for (idx, fv) in fields.iter().enumerate() {
                let (off, fty) = wasm_field_offset(ctx.module, &env_ty, idx as u32);
                if fty.is_aggregate() {
                    let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                    b.local_get(ctx.tmp_ptr);
                    if off > 0 {
                        b.i32_const(off as i32);
                        b.i32_add();
                    }
                    b.local_get(get(*fv));
                    b.i32_const(fsz as i32);
                    b.call(rt.mem_copy);
                } else {
                    b.local_get(ctx.tmp_ptr);
                    b.local_get(get(*fv));
                    match ir_to_valtype(&fty) {
                        ValType::I32 => b.i32_store(2, off),
                        ValType::I64 => b.i64_store(3, off),
                        ValType::F64 => b.f64_store(3, off),
                        ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                    }
                }
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::ClosureEnvGet {
            env,
            struct_id,
            field_index,
        } => {
            let env_ty = IrType::Struct(*struct_id);
            let (off, fty) = wasm_field_offset(ctx.module, &env_ty, *field_index);
            if fty.is_aggregate() {
                let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                b.local_get(get(*env));
                if off > 0 {
                    b.i32_const(off as i32);
                    b.i32_add();
                }
                b.i32_const(fsz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(get(*env));
                match ir_to_valtype(&fty) {
                    ValType::I32 => b.i32_load(2, off),
                    ValType::I64 => b.i64_load(3, off),
                    ValType::F64 => b.f64_load(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }
        InstKind::MakeClosure { func, env } => {
            let slot = ctx.fn_table_slots[func];
            b.i64_const(((slot as u64) << 32) as i64);
            if let Some(ev) = env {
                b.local_get(get(*ev));
                b.i64_extend_i32_u();
                b.i64_or();
            }
            b.local_set(dst);
        }
        InstKind::CallIndirect { callee, args } => {
            let (callee_slot, callee_ty) = &val_slots[callee];
            let Some((params, ret_ty)) = peel_fn_sig(callee_ty) else {
                return Err(Diagnostic::error(
                    "E0902",
                    format!("call_indirect target has non-function type `{callee_ty}`"),
                    inst.span,
                ));
            };
            let mut wparams = Vec::with_capacity(1 + params.len());
            wparams.push(ValType::I32);
            wparams.extend(params.iter().map(ir_to_valtype));
            let wresults = vec![ir_to_valtype(ret_ty)];
            let type_idx = ctx.indirect_types[&(wparams, wresults)];

            // Arg 0: closure environment pointer (low 32 bits)
            b.local_get(*callee_slot);
            b.i32_wrap_i64();
            // Explicit call arguments
            for a in args {
                b.local_get(get(*a));
            }
            // Indirect table slot index (high 32 bits)
            b.local_get(*callee_slot);
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_wrap_i64();
            b.call_indirect(type_idx);
            b.local_set(dst);
        }

        // DynamicMoney (inline 16-byte struct: currency:String @ 0, amount:DecPtr @ 8)
        InstKind::MakeDynamicMoney { currency, amount } => {
            b.i32_const(16);
            b.call(rt.alloc);
            b.local_tee(ctx.tmp_ptr);
            b.local_get(get(*currency));
            b.i64_store(3, 0);
            b.local_get(ctx.tmp_ptr);
            b.local_get(get(*amount));
            b.i32_store(2, 8);
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::DynamicMoneyCurrency(v) => {
            b.local_get(get(*v));
            b.i64_load(3, 0);
            b.local_set(dst);
        }
        InstKind::DynamicMoneyAmount(v) => {
            b.local_get(get(*v));
            b.i32_load(2, 8);
            b.local_set(dst);
        }

        // First-class Option<T> (inline block: tag=0 None, tag=1 Some)
        InstKind::MakeNone => {
            let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            b.i32_const(sz as i32);
            b.call(rt.alloc);
            b.local_tee(ctx.tmp_ptr);
            b.i32_const(0);
            b.i32_store(2, 0);
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::MakeSome(val) => {
            let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            let inner = match &inst.ty {
                IrType::Option(t) => t.as_ref().clone(),
                _ => IrType::Unit,
            };
            let off = wasm_option_payload_offset(ctx.module, &inner);
            b.i32_const(sz as i32);
            b.call(rt.alloc);
            b.local_tee(ctx.tmp_ptr);
            b.i32_const(1);
            b.i32_store(2, 0);
            if inner.is_aggregate() {
                let (isz, _) = wasm_type_layout(ctx.module, &inner);
                b.local_get(ctx.tmp_ptr);
                b.i32_const(off as i32);
                b.i32_add();
                b.local_get(get(*val));
                b.i32_const(isz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*val));
                match ir_to_valtype(&inner) {
                    ValType::I32 => b.i32_store(2, off),
                    ValType::I64 => b.i64_store(3, off),
                    ValType::F64 => b.f64_store(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::OptionIsSome(opt) => {
            b.local_get(get(*opt));
            b.i32_load(2, 0);
            b.i32_const(0);
            b.i32_ne();
            b.local_set(dst);
        }
        InstKind::OptionUnwrap(opt) => {
            let (opt_slot, opt_ty) = &val_slots[opt];
            let inner = match opt_ty {
                IrType::Option(t) => t.as_ref().clone(),
                IrType::Ref { inner: r, .. } => match r.as_ref() {
                    IrType::Option(t) => t.as_ref().clone(),
                    _ => IrType::Unit,
                },
                _ => IrType::Unit,
            };
            let off = wasm_option_payload_offset(ctx.module, &inner);
            b.local_get(*opt_slot);
            b.i32_load(2, 0);
            b.i32_eqz();
            b.if_(BlockType::Empty);
            b.i32_const(AbiStatus::UnwrapNone as i32);
            b.call(rt.trap);
            b.end();
            if inner.is_aggregate() {
                let (isz, _) = wasm_type_layout(ctx.module, &inner);
                b.local_get(*opt_slot);
                b.i32_const(off as i32);
                b.i32_add();
                b.i32_const(isz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(*opt_slot);
                match ir_to_valtype(&inner) {
                    ValType::I32 => b.i32_load(2, off),
                    ValType::I64 => b.i64_load(3, off),
                    ValType::F64 => b.f64_load(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }

        // Algebraic Enums (ADT tagged union in linear memory: tag:i32 @ 0 + inline payload)
        InstKind::EnumNew {
            variant, fields, ..
        } => {
            let (total_sz, _) = wasm_type_layout(ctx.module, &inst.ty);
            b.i32_const(total_sz as i32);
            b.call(rt.alloc);
            b.local_tee(ctx.tmp_ptr);
            b.i32_const(*variant as i32);
            b.i32_store(2, 0);
            for (idx, fv) in fields.iter().enumerate() {
                let (off, fty) =
                    wasm_enum_field_offset(ctx.module, &inst.ty, *variant, idx as u32);
                if fty.is_aggregate() {
                    let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                    b.local_get(ctx.tmp_ptr);
                    b.i32_const(off as i32);
                    b.i32_add();
                    b.local_get(get(*fv));
                    b.i32_const(fsz as i32);
                    b.call(rt.mem_copy);
                } else {
                    b.local_get(ctx.tmp_ptr);
                    b.local_get(get(*fv));
                    match ir_to_valtype(&fty) {
                        ValType::I32 => b.i32_store(2, off),
                        ValType::I64 => b.i64_store(3, off),
                        ValType::F64 => b.f64_store(3, off),
                        ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                    }
                }
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::EnumTag(v) => {
            b.local_get(get(*v));
            b.i32_load(2, 0);
            b.i64_extend_i32_u();
            b.local_set(dst);
        }
        InstKind::EnumField {
            base,
            variant,
            field_index,
        } => {
            let (base_slot, base_ty) = &val_slots[base];
            let (off, fty) = wasm_enum_field_offset(ctx.module, base_ty, *variant, *field_index);
            if fty.is_aggregate() {
                let (fsz, _) = wasm_type_layout(ctx.module, &fty);
                b.local_get(*base_slot);
                b.i32_const(off as i32);
                b.i32_add();
                b.i32_const(fsz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(*base_slot);
                match ir_to_valtype(&fty) {
                    ValType::I32 => b.i32_load(2, off),
                    ValType::I64 => b.i64_load(3, off),
                    ValType::F64 => b.f64_load(3, off),
                    ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
                }
            }
            b.local_set(dst);
        }

        // Result<T, E>
        InstKind::MakeOk(val) => {
            let (vslot, vty) = &val_slots[val];
            b.local_get(*vslot);
            if ir_to_valtype(vty) == ValType::I32 {
                b.i64_extend_i32_u();
            }
            b.call(rt.res_ok);
            b.local_set(dst);
        }
        InstKind::MakeErr(val) => {
            let (vslot, vty) = &val_slots[val];
            b.local_get(*vslot);
            if ir_to_valtype(vty) == ValType::I64 {
                b.i32_wrap_i64();
            }
            b.call(rt.res_err);
            b.local_set(dst);
        }
        InstKind::ResultIsOk(res) => {
            b.local_get(get(*res));
            b.i32_load(2, 0);
            b.i32_eqz();
            b.local_set(dst);
        }
        InstKind::ResultIsErr(res) => {
            b.local_get(get(*res));
            b.i32_load(2, 0);
            b.i32_const(0);
            b.i32_ne();
            b.local_set(dst);
        }
        InstKind::ResultUnwrap(res) => {
            b.local_get(get(*res));
            b.call(rt.res_unwrap);
            if ir_to_valtype(&inst.ty) == ValType::I32 {
                b.i32_wrap_i64();
            }
            b.local_set(dst);
        }
        InstKind::ResultUnwrapErr(res) => {
            b.local_get(get(*res));
            b.i32_load(2, 4);
            if ir_to_valtype(&inst.ty) == ValType::I64 {
                b.i64_extend_i32_s();
            }
            b.local_set(dst);
        }

        // Financial Money<C> & Rate<From, To> (zero-overhead wrapper over Decimal ptr)
        InstKind::MakeMoney { amount, .. }
        | InstKind::MoneyAmount(amount)
        | InstKind::MakeRate { factor: amount, .. } => {
            b.local_get(get(*amount));
            b.local_set(dst);
        }
        InstKind::MoneyConvert {
            money,
            rate,
            scale,
            mode,
        } => {
            // raw = money * rate; rounded = round(raw, scale, mode) -> Result<Money<To>, DecimalError>
            b.local_get(get(*money));
            b.local_get(get(*rate));
            b.call(rt.dec_mul);
            b.local_get(get(*scale));
            b.i32_wrap_i64();
            b.local_get(get(*mode));
            b.call(rt.dec_round);
            b.local_set(dst);
        }

        // Calls & I/O
        InstKind::Call { callee, args } => {
            for a in args {
                b.local_get(get(*a));
            }
            b.call(fn_map[callee]);
            let callee_fn = &ctx.module.functions[callee.0 as usize];
            if callee_fn.extern_abi.is_some() && callee_fn.return_type == IrType::Unit {
                b.i32_const(0);
            }
            b.local_set(dst);
        }
        InstKind::ExternCall { callee, args } => {
            for a in args {
                b.local_get(get(*a));
            }
            b.call(ctx.ext_map[callee]);
            let ext_fn = &ctx.module.extern_functions[callee.0 as usize];
            if ext_fn.return_type == IrType::Unit {
                b.i32_const(0);
            }
            b.local_set(dst);
        }
        InstKind::PrintStr(v) => {
            b.local_get(get(*v));
            b.call(rt.print_str);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::PrintInt(v) => {
            b.local_get(get(*v));
            b.call(rt.print_i64);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::PrintDec(v) => {
            b.local_get(get(*v));
            b.call(rt.print_dec);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::PrintBool(v) => {
            b.local_get(get(*v));
            b.call(rt.print_bool);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::Assert { cond, msg } => {
            b.local_get(get(*cond));
            b.i32_eqz();
            b.if_(BlockType::Empty);
            if let Some(sid) = msg {
                let (ptr, len) = strings[sid.0 as usize];
                b.i32_const(2); // stderr
                b.i32_const(ptr);
                b.i32_const(len);
                b.call(rt.write_fd);
            }
            b.i32_const(AbiStatus::AssertionFailed as i32);
            b.call(rt.trap);
            b.end();
            b.i32_const(0);
            b.local_set(dst);
        }
    }
    Ok(())
}
