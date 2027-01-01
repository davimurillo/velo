//! Code generation backends for VELO (VELO-ADR-002).
//!
//! Defines the backend-independent [`CodegenBackend`] trait and implements the
//! first official compiled backend: WebAssembly Core + WASI Preview 1.

pub mod bindings;
pub mod llvm;
mod llvm_region;
pub mod wasm_bin;
mod wasm_m14_runtime;
mod wasm_m17_runtime;
mod wasm_m19_runtime;
mod wasm_m20_runtime;
mod wasm_copy;
mod wasm_loop;
mod wasm_region;
mod wasm_runtime;
mod wasm_sys;
mod wasm_unbox;

pub use bindings::{emit_c_header, emit_web_bindings};
pub use llvm::LlvmIrBackend;

use std::collections::{HashMap, HashSet};
use velo_diagnostics::Diagnostic;
use velo_ir::{
    CmpOp, ExternFuncId, FuncId, InstKind, IrFunction, IrModule, IrType, SysOp, Terminator, ValueId,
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

        // `Decimal` constants are immutable static records (VELO-SPEC-041): no allocation at run time
        let mut dec_consts: HashMap<(bool, u128, u8), i32> = HashMap::new();
        static_data.next_offset = (static_data.next_offset + 7) & !7;
        for inst in ir.functions.iter().flat_map(|f| &f.blocks).flat_map(|bb| &bb.instructions) {
            if let InstKind::ConstDecimal(d) = &inst.kind {
                let key = d.into_sign_magnitude();
                dec_consts.entry(key).or_insert_with(|| {
                    let (neg, mag, scale) = key;
                    let mut rec = Vec::with_capacity(24);
                    rec.extend_from_slice(&mag.to_le_bytes());
                    rec.extend_from_slice(&(scale as u32).to_le_bytes());
                    rec.extend_from_slice(&(neg as u32).to_le_bytes());
                    static_data.intern(&mut wasm, &rec).0
                });
            }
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

        let wasi_needs = wasm_m19_runtime::WasiImportNeeds::scan(ir);
        let rt = emit_runtime(&mut wasm, &static_data, heap_start, wasi_needs);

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
                            wasm.require_indirect_table();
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

        let regions = wasm_region::build_regions(ir, &mut wasm, &rt);
        let loops = wasm_loop::build_loops(ir, &mut wasm, &rt, &regions);
        let fresh_results = wasm_copy::fresh_result_functions(ir);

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
                &dec_consts,
                &regions,
                &loops,
                &fresh_results,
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
        | IrType::Box(_)
        | IrType::RawPtr { .. }
        | IrType::Arena
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr
        | IrType::Struct(_)
        | IrType::Enum(_)
        | IrType::Tuple(_) => ValType::I32,
        IrType::I8
        | IrType::I16
        | IrType::I32
        | IrType::I64
        | IrType::U8
        | IrType::U16
        | IrType::U32
        | IrType::U64
        | IrType::String
        | IrType::Slice(_)
        | IrType::MutSlice(_)
        | IrType::Fn { .. } => ValType::I64,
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
        | IrType::Box(_)
        | IrType::RawPtr { .. }
        | IrType::Arena
        | IrType::HashMap(_, _)
        | IrType::CancelToken
        | IrType::OpaquePtr => (4, 4),
        IrType::DynamicMoney => (16, 8),
        IrType::I8 | IrType::U8 => (1, 1),
        IrType::I16 | IrType::U16 => (2, 2),
        IrType::I32 | IrType::U32 => (4, 4),
        IrType::I64
        | IrType::U64
        | IrType::F64
        | IrType::String
        | IrType::Slice(_)
        | IrType::MutSlice(_)
        | IrType::Fn { .. } => (8, 8),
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
    dec_consts: &HashMap<(bool, u128, u8), i32>,
    regions: &wasm_region::Regions,
    loops: &wasm_loop::Loops,
    fresh_results: &HashSet<FuncId>,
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
    let mut const_ptrs: HashMap<ValueId, i32> = HashMap::new();
    for bb in &func.blocks {
        for inst in &bb.instructions {
            let slot = param_count + b.add_local(ir_to_valtype(&inst.ty));
            val_slots.insert(inst.result, (slot, inst.ty.clone()));
            if let InstKind::ConstDecimal(d) = &inst.kind {
                const_ptrs.insert(inst.result, dec_consts[&d.into_sign_magnitude()]);
            }
            if let InstKind::ConstInt(v) = inst.kind
                && v != 0
            {
                nonzero_ints.insert(inst.result);
            }
        }
    }

    let tmp_ptr = param_count + b.add_local(ValType::I32);
    let tmp_ptr2 = param_count + b.add_local(ValType::I32);
    let tmp_i64 = param_count + b.add_local(ValType::I64);
    let tmp_i64_2 = param_count + b.add_local(ValType::I64);
    let region_mark = param_count + b.add_local(ValType::I32);

    let loops = loops.for_function(func, &mut b, param_count);
    let owned_results = wasm_copy::owned_results(func, fresh_results);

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
        const_ptrs: &const_ptrs,
        regions,
        loops: &loops,
        owned_results: &owned_results,
        region_mark,
        tmp_ptr,
        tmp_ptr2,
        tmp_i64,
        tmp_i64_2,
    };

    if let Some(plan) = wasm_unbox::Plan::build(func, &mut b, param_count, regions) {
        let pc = param_count + b.add_local(ValType::I32);
        wasm_unbox::emit_function(&mut b, &plan, &ctx, pc, is_void_extern)?;
        return Ok(b);
    }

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
        ctx.loops.emit_edge(&mut b, &ctx, idx, &bb.terminator, Default::default);
        wasm_unbox::emit_terminator(&mut b, &bb.terminator, &ctx, pc, is_void_extern, loop_depth, |t| {
            t as i32
        });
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
    /// Static record of each `ConstDecimal`.
    const_ptrs: &'a HashMap<ValueId, i32>,
    /// Callees whose allocations are released on return (VELO-SPEC-042).
    regions: &'a wasm_region::Regions,
    /// Loops that release memory at their back edges (VELO-SPEC-045).
    loops: &'a wasm_loop::FuncLoops<'a>,
    /// Results whose payload needs no copy when read (VELO-SPEC-046).
    owned_results: &'a HashSet<ValueId>,
    region_mark: u32,
    tmp_ptr: u32,
    tmp_ptr2: u32,
    tmp_i64: u32,
    tmp_i64_2: u32,
}

/// Turns the address of a place into a reference to it: aggregates are referenced by address, any
/// other value (a `Vec` is a handle) by itself.
fn load_unless_aggregate(b: &mut FuncBody, ref_ty: &IrType) {
    if let IrType::Ref { inner, .. } = ref_ty
        && !inner.is_aggregate()
    {
        emit_wasm_load(b, inner, 0);
    }
}

fn emit_wasm_load(b: &mut FuncBody, ty: &IrType, off: u32) {
    match ty {
        IrType::I8 => b.i64_load8_s(0, off),
        IrType::U8 => b.i64_load8_u(0, off),
        IrType::I16 => b.i64_load16_s(1, off),
        IrType::U16 => b.i64_load16_u(1, off),
        IrType::I32 => b.i64_load32_s(2, off),
        IrType::U32 => b.i64_load32_u(2, off),
        IrType::I64 | IrType::U64 => b.i64_load(3, off),
        IrType::Ref { inner, .. } => emit_wasm_load(b, inner, off),
        _ => match ir_to_valtype(ty) {
            ValType::I32 => b.i32_load(2, off),
            ValType::I64 => b.i64_load(3, off),
            ValType::F64 => b.f64_load(3, off),
            ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
        },
    }
}

fn emit_wasm_store(b: &mut FuncBody, ty: &IrType, off: u32) {
    match ty {
        IrType::I8 | IrType::U8 => b.i64_store8(0, off),
        IrType::I16 | IrType::U16 => b.i64_store16(1, off),
        IrType::I32 | IrType::U32 => b.i64_store32(2, off),
        IrType::I64 | IrType::U64 => b.i64_store(3, off),
        IrType::Ref { inner, .. } => emit_wasm_store(b, inner, off),
        _ => match ir_to_valtype(ty) {
            ValType::I32 => b.i32_store(2, off),
            ValType::I64 => b.i64_store(3, off),
            ValType::F64 => b.f64_store(3, off),
            ValType::F32 => unreachable!("VELO IR lowers floats to F64"),
        },
    }
}

fn emit_wasm_swap_ptrs(
    b: &mut FuncBody,
    elem_ty: &IrType,
    elem_sz: u32,
    ptr_i: u32,
    ptr_j: u32,
    dst: u32,
    ctx: &EmitCtx<'_>,
) {
    let rt = ctx.rt;
    if !elem_ty.is_aggregate() && ir_to_valtype(elem_ty) == ValType::I64 {
        b.local_get(ptr_i);
        emit_wasm_load(b, elem_ty, 0);
        b.local_set(ctx.tmp_i64);
        b.local_get(ptr_i);
        b.local_get(ptr_j);
        emit_wasm_load(b, elem_ty, 0);
        emit_wasm_store(b, elem_ty, 0);
        b.local_get(ptr_j);
        b.local_get(ctx.tmp_i64);
        emit_wasm_store(b, elem_ty, 0);
    } else if !elem_ty.is_aggregate() && ir_to_valtype(elem_ty) == ValType::I32 {
        // dst is an i32 Unit local — safe to reuse as temporary before storing 0
        b.local_get(ptr_i);
        b.i32_load(2, 0);
        b.local_set(dst);
        b.local_get(ptr_i);
        b.local_get(ptr_j);
        b.i32_load(2, 0);
        b.i32_store(2, 0);
        b.local_get(ptr_j);
        b.local_get(dst);
        b.i32_store(2, 0);
    } else {
        b.local_get(ptr_i);
        b.i32_const(elem_sz as i32);
        b.call(rt.mem_clone);
        b.local_set(dst);
        b.local_get(ptr_i);
        b.local_get(ptr_j);
        b.i32_const(elem_sz as i32);
        b.call(rt.mem_copy);
        b.local_get(ptr_j);
        b.local_get(dst);
        b.i32_const(elem_sz as i32);
        b.call(rt.mem_copy);
    }
    b.i32_const(0);
    b.local_set(dst);
}

fn emit_wasm_canon(b: &mut FuncBody, ty: &IrType) {
    match ty {
        IrType::I8 => {
            b.i64_const(56);
            b.i64_shl();
            b.i64_const(56);
            b.i64_shr_s();
        }
        IrType::I16 => {
            b.i64_const(48);
            b.i64_shl();
            b.i64_const(48);
            b.i64_shr_s();
        }
        IrType::I32 => {
            b.i64_const(32);
            b.i64_shl();
            b.i64_const(32);
            b.i64_shr_s();
        }
        IrType::U8 => {
            b.i64_const(0xFF);
            b.i64_and();
        }
        IrType::U16 => {
            b.i64_const(0xFFFF);
            b.i64_and();
        }
        IrType::U32 => {
            b.i64_const(0xFFFF_FFFF);
            b.i64_and();
        }
        _ => {}
    }
}

fn canon_const_int(v: i64, ty: &IrType) -> i64 {
    match ty {
        IrType::I8 => v as i8 as i64,
        IrType::I16 => v as i16 as i64,
        IrType::I32 => v as i32 as i64,
        IrType::U8 => v as u8 as i64,
        IrType::U16 => v as u16 as i64,
        IrType::U32 => v as u32 as i64,
        _ => v,
    }
}

fn emit_wasm_int_checked_bin(
    b: &mut FuncBody,
    ty: &IrType,
    op: u8, // 0 = add, 1 = sub, 2 = mul
    l_slot: u32,
    r_slot: u32,
    dst: u32,
    ctx: &EmitCtx<'_>,
) {
    let rt = ctx.rt;
    match ty {
        IrType::I8 | IrType::I16 | IrType::I32 => {
            let it = ty.int_type().unwrap();
            let min_v = it.min_i128() as i64;
            let max_v = it.max_i128() as i64;
            b.local_get(l_slot);
            b.local_get(r_slot);
            match op {
                0 => b.i64_add(),
                1 => b.i64_sub(),
                _ => b.i64_mul(),
            }
            b.local_tee(ctx.tmp_i64);
            b.i64_const(min_v);
            b.i64_lt_s();
            b.local_get(ctx.tmp_i64);
            b.i64_const(max_v);
            b.i64_gt_s();
            b.i32_or();
            b.if_(BlockType::Empty);
            b.i32_const(AbiStatus::Overflow as i32);
            b.call(rt.trap);
            b.end();
            b.local_get(ctx.tmp_i64);
            b.local_set(dst);
        }
        IrType::U8 | IrType::U16 | IrType::U32 => {
            let max_v = ty.int_type().unwrap().max_i128() as i64;
            if op == 1 {
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_lt_u();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_sub();
                b.local_set(dst);
            } else {
                b.local_get(l_slot);
                b.local_get(r_slot);
                if op == 0 {
                    b.i64_add();
                } else {
                    b.i64_mul();
                }
                b.local_tee(ctx.tmp_i64);
                b.i64_const(max_v);
                b.i64_gt_u();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(ctx.tmp_i64);
                b.local_set(dst);
            }
        }
        IrType::U64 => match op {
            0 => {
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_add();
                b.local_tee(ctx.tmp_i64);
                b.local_get(l_slot);
                b.i64_lt_u();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(ctx.tmp_i64);
                b.local_set(dst);
            }
            1 => {
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_lt_u();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_sub();
                b.local_set(dst);
            }
            _ => {
                b.local_get(l_slot);
                b.local_get(r_slot);
                b.i64_mul();
                b.local_set(ctx.tmp_i64);
                b.local_get(l_slot);
                b.i64_const(0);
                b.i64_ne();
                b.if_(BlockType::Empty);
                b.local_get(ctx.tmp_i64);
                b.local_get(l_slot);
                b.i64_div_u();
                b.local_get(r_slot);
                b.i64_ne();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.end();
                b.local_get(ctx.tmp_i64);
                b.local_set(dst);
            }
        },
        _ => {
            // I64 checked signed overflow
            match op {
                0 => {
                    b.local_get(l_slot);
                    b.local_get(r_slot);
                    b.i64_add();
                    b.local_set(ctx.tmp_i64);
                    // overflow iff ((l ^ res) & (r ^ res)) < 0
                    b.local_get(l_slot);
                    b.local_get(ctx.tmp_i64);
                    b.i64_xor();
                    b.local_get(r_slot);
                    b.local_get(ctx.tmp_i64);
                    b.i64_xor();
                    b.i64_and();
                    b.i64_const(0);
                    b.i64_lt_s();
                    b.if_(BlockType::Empty);
                    b.i32_const(AbiStatus::Overflow as i32);
                    b.call(rt.trap);
                    b.end();
                    b.local_get(ctx.tmp_i64);
                    b.local_set(dst);
                }
                1 => {
                    b.local_get(l_slot);
                    b.local_get(r_slot);
                    b.i64_sub();
                    b.local_set(ctx.tmp_i64);
                    // overflow iff ((l ^ r) & (l ^ res)) < 0
                    b.local_get(l_slot);
                    b.local_get(r_slot);
                    b.i64_xor();
                    b.local_get(l_slot);
                    b.local_get(ctx.tmp_i64);
                    b.i64_xor();
                    b.i64_and();
                    b.i64_const(0);
                    b.i64_lt_s();
                    b.if_(BlockType::Empty);
                    b.i32_const(AbiStatus::Overflow as i32);
                    b.call(rt.trap);
                    b.end();
                    b.local_get(ctx.tmp_i64);
                    b.local_set(dst);
                }
                _ => {
                    b.local_get(l_slot);
                    b.local_get(r_slot);
                    b.i64_mul();
                    b.local_set(ctx.tmp_i64);
                    // Guard MIN * -1 before dividing
                    b.local_get(l_slot);
                    b.i64_const(i64::MIN);
                    b.i64_eq();
                    b.local_get(r_slot);
                    b.i64_const(-1);
                    b.i64_eq();
                    b.i32_and();
                    b.if_(BlockType::Empty);
                    b.i32_const(AbiStatus::Overflow as i32);
                    b.call(rt.trap);
                    b.end();
                    b.local_get(l_slot);
                    b.i64_const(0);
                    b.i64_ne();
                    b.if_(BlockType::Empty);
                    b.local_get(ctx.tmp_i64);
                    b.local_get(l_slot);
                    b.i64_div_s();
                    b.local_get(r_slot);
                    b.i64_ne();
                    b.if_(BlockType::Empty);
                    b.i32_const(AbiStatus::Overflow as i32);
                    b.call(rt.trap);
                    b.end();
                    b.end();
                    b.local_get(ctx.tmp_i64);
                    b.local_set(dst);
                }
            }
        }
    }
}

impl EmitCtx<'_> {
    fn const_ptr(&self, v: ValueId) -> i32 {
        self.const_ptrs[&v]
    }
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
            b.i64_const(canon_const_int(*v, &inst.ty));
            b.local_set(dst);
        }
        InstKind::ConstDecimal(_) => {
            b.i32_const(ctx.const_ptr(inst.result));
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
                emit_wasm_load(b, &leaf_ty, off);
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
                    emit_wasm_store(b, &fty, off);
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
                emit_wasm_load(b, &fty, off);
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
                emit_wasm_store(b, &leaf_ty, off);
            }
            b.i32_const(0);
            b.local_set(dst);
        }

        // Fixed-width integer ops (`Int8..Int64`, `UInt8..UInt64`, checked overflow + bitwise)
        InstKind::IntAdd(l, r) => emit_wasm_int_checked_bin(b, &inst.ty, 0, get(*l), get(*r), dst, ctx),
        InstKind::IntSub(l, r) => emit_wasm_int_checked_bin(b, &inst.ty, 1, get(*l), get(*r), dst, ctx),
        InstKind::IntMul(l, r) => emit_wasm_int_checked_bin(b, &inst.ty, 2, get(*l), get(*r), dst, ctx),
        InstKind::IntDiv(l, r) => {
            if !nonzero_ints.contains(r) {
                b.local_get(get(*r));
                b.i64_eqz();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::DivisionByZero as i32);
                b.call(rt.trap);
                b.end();
            }
            if inst.ty.is_signed_int() {
                let min_v = inst.ty.int_type().unwrap().min_i128() as i64;
                b.local_get(get(*l));
                b.i64_const(min_v);
                b.i64_eq();
                b.local_get(get(*r));
                b.i64_const(-1);
                b.i64_eq();
                b.i32_and();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(get(*l));
                b.local_get(get(*r));
                b.i64_div_s();
            } else {
                b.local_get(get(*l));
                b.local_get(get(*r));
                b.i64_div_u();
            }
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
            if inst.ty.is_signed_int() {
                let min_v = inst.ty.int_type().unwrap().min_i128() as i64;
                b.local_get(get(*l));
                b.i64_const(min_v);
                b.i64_eq();
                b.local_get(get(*r));
                b.i64_const(-1);
                b.i64_eq();
                b.i32_and();
                b.if_(BlockType::Empty);
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.trap);
                b.end();
                b.local_get(get(*l));
                b.local_get(get(*r));
                b.i64_rem_s();
            } else {
                b.local_get(get(*l));
                b.local_get(get(*r));
                b.i64_rem_u();
            }
            b.local_set(dst);
        }
        InstKind::IntNeg(v) => {
            let min_v = inst.ty.int_type().map(|it| it.min_i128() as i64).unwrap_or(i64::MIN);
            b.local_get(get(*v));
            b.i64_const(min_v);
            b.i64_eq();
            b.if_(BlockType::Empty);
            b.i32_const(AbiStatus::Overflow as i32);
            b.call(rt.trap);
            b.end();
            b.i64_const(0);
            b.local_get(get(*v));
            b.i64_sub();
            b.local_set(dst);
        }
        InstKind::IntCmp(op, l, r) => {
            let signed = val_slots[l].1.is_signed_int();
            b.local_get(get(*l));
            b.local_get(get(*r));
            match (op, signed) {
                (CmpOp::Eq, _) => b.i64_eq(),
                (CmpOp::Ne, _) => b.i64_ne(),
                (CmpOp::Lt, true) => b.i64_lt_s(),
                (CmpOp::Lt, false) => b.i64_lt_u(),
                (CmpOp::Le, true) => b.i64_le_s(),
                (CmpOp::Le, false) => b.i64_le_u(),
                (CmpOp::Gt, true) => b.i64_gt_s(),
                (CmpOp::Gt, false) => b.i64_gt_u(),
                (CmpOp::Ge, true) => b.i64_ge_s(),
                (CmpOp::Ge, false) => b.i64_ge_u(),
            }
            b.local_set(dst);
        }
        InstKind::IntBitAnd(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_and();
            b.local_set(dst);
        }
        InstKind::IntBitOr(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_or();
            b.local_set(dst);
        }
        InstKind::IntBitXor(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_xor();
            b.local_set(dst);
        }
        InstKind::IntBitNot(v) => {
            b.local_get(get(*v));
            b.i64_const(-1);
            b.i64_xor();
            emit_wasm_canon(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::IntShl(l, r) => {
            let bits = inst.ty.int_bits().unwrap_or(64) as i64;
            b.local_get(get(*r));
            b.i64_const(bits);
            b.i64_ge_u();
            b.if_(BlockType::Empty);
            b.i32_const(AbiStatus::Overflow as i32);
            b.call(rt.trap);
            b.end();
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_shl();
            emit_wasm_canon(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::IntShr(l, r) => {
            let bits = inst.ty.int_bits().unwrap_or(64) as i64;
            b.local_get(get(*r));
            b.i64_const(bits);
            b.i64_ge_u();
            b.if_(BlockType::Empty);
            b.i32_const(AbiStatus::Overflow as i32);
            b.call(rt.trap);
            b.end();
            b.local_get(get(*l));
            b.local_get(get(*r));
            if inst.ty.is_signed_int() {
                b.i64_shr_s();
            } else {
                b.i64_shr_u();
            }
            b.local_set(dst);
        }
        InstKind::IntWrapAdd(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_add();
            emit_wasm_canon(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::IntWrapSub(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_sub();
            emit_wasm_canon(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::IntWrapMul(l, r) => {
            b.local_get(get(*l));
            b.local_get(get(*r));
            b.i64_mul();
            emit_wasm_canon(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::IntRotL(v, n) | InstKind::IntRotR(v, n) => {
            let is_left = matches!(inst.kind, InstKind::IntRotL(_, _));
            let bits = inst.ty.int_bits().unwrap_or(64);
            match bits {
                64 => {
                    b.local_get(get(*v));
                    b.local_get(get(*n));
                    if is_left {
                        b.i64_rotl();
                    } else {
                        b.i64_rotr();
                    }
                    b.local_set(dst);
                }
                32 => {
                    b.local_get(get(*v));
                    b.i32_wrap_i64();
                    b.local_get(get(*n));
                    b.i32_wrap_i64();
                    if is_left {
                        b.i32_rotl();
                    } else {
                        b.i32_rotr();
                    }
                    if inst.ty.is_signed_int() {
                        b.i64_extend_i32_s();
                    } else {
                        b.i64_extend_i32_u();
                    }
                    b.local_set(dst);
                }
                _ => {
                    // 8-bit or 16-bit rotate: u = v & mask; k = n & (W-1); k2 = (W - k) & (W-1)
                    let mask = inst.ty.int_type().unwrap().mask_u64() as i64;
                    let w = bits as i64;
                    let w_mask = w - 1;
                    b.local_get(get(*v));
                    b.i64_const(mask);
                    b.i64_and();
                    b.local_set(ctx.tmp_i64); // u
                    b.local_get(get(*n));
                    b.i64_const(w_mask);
                    b.i64_and();
                    b.local_set(ctx.tmp_i64_2); // k
                    if is_left {
                        // (u << k) | (u >> ((W - k) & (W - 1)))
                        b.local_get(ctx.tmp_i64);
                        b.local_get(ctx.tmp_i64_2);
                        b.i64_shl();
                        b.local_get(ctx.tmp_i64);
                        b.i64_const(w);
                        b.local_get(ctx.tmp_i64_2);
                        b.i64_sub();
                        b.i64_const(w_mask);
                        b.i64_and();
                        b.i64_shr_u();
                    } else {
                        // (u >> k) | (u << ((W - k) & (W - 1)))
                        b.local_get(ctx.tmp_i64);
                        b.local_get(ctx.tmp_i64_2);
                        b.i64_shr_u();
                        b.local_get(ctx.tmp_i64);
                        b.i64_const(w);
                        b.local_get(ctx.tmp_i64_2);
                        b.i64_sub();
                        b.i64_const(w_mask);
                        b.i64_and();
                        b.i64_shl();
                    }
                    b.i64_or();
                    emit_wasm_canon(b, &inst.ty);
                    b.local_set(dst);
                }
            }
        }
        InstKind::IntCast { src, dst_ty, .. } => {
            b.local_get(get(*src));
            emit_wasm_canon(b, dst_ty);
            b.local_set(dst);
        }
        InstKind::IntTryCast {
            src,
            src_ty,
            dst_ty,
        } => {
            let src_it = src_ty.int_type().unwrap();
            let dst_it = dst_ty.int_type().unwrap();
            if dst_it.can_widen_losslessly_from(src_it) {
                b.local_get(get(*src));
                emit_wasm_canon(b, dst_ty);
                b.call(rt.res_ok);
                b.local_set(dst);
            } else {
                // Evaluate in_range: i32 (1 = ok, 0 = overflow)
                if !src_it.is_signed() {
                    // src >= 0 always; check src <= dst_max (unsigned)
                    b.local_get(get(*src));
                    b.i64_const(dst_it.max_i128() as u64 as i64);
                    b.i64_le_u();
                } else if !dst_it.is_signed() {
                    // src is signed, dst is unsigned (min == 0)
                    b.local_get(get(*src));
                    b.i64_const(0);
                    b.i64_ge_s();
                    if dst_it.max_i128() < src_it.max_i128() {
                        b.local_get(get(*src));
                        b.i64_const(dst_it.max_i128() as i64);
                        b.i64_le_s();
                        b.i32_and();
                    }
                } else {
                    // both signed, narrowing: dst_min <= src && src <= dst_max
                    b.local_get(get(*src));
                    b.i64_const(dst_it.min_i128() as i64);
                    b.i64_ge_s();
                    b.local_get(get(*src));
                    b.i64_const(dst_it.max_i128() as i64);
                    b.i64_le_s();
                    b.i32_and();
                }
                b.if_(BlockType::Empty);
                b.local_get(get(*src));
                emit_wasm_canon(b, dst_ty);
                b.call(rt.res_ok);
                b.local_set(dst);
                b.else_();
                b.i32_const(AbiStatus::Overflow as i32);
                b.call(rt.res_err);
                b.local_set(dst);
                b.end();
            }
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
        InstKind::StrAsBytes(s) => {
            b.local_get(get(*s));
            b.call(rt.str_as_bytes);
            b.local_set(dst);
        }
        InstKind::StrFromUtf8(bytes_v) => {
            let v = get(*bytes_v);
            b.local_get(v);
            b.i32_load(2, 0);
            b.local_get(v);
            b.i32_load(2, 4);
            b.call(rt.mem_clone);
            b.local_get(v);
            b.i32_load(2, 4);
            b.call(rt.str_from_utf8);
            b.local_set(dst);
        }
        InstKind::StrByteAt { str_val, index } => {
            b.local_get(get(*str_val));
            b.local_get(get(*index));
            b.call(rt.str_byte_at);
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
                emit_wasm_store(b, v_ty, 0);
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
        InstKind::TaskEffectBarrier
        | InstKind::BatchNext { .. }
        | InstKind::BatchEnd(_) => {
            b.i32_const(0);
            b.local_set(dst);
        }
        // WASM has one thread: every call is made when its result is asked for.
        InstKind::BatchStart { .. } => {
            b.i64_const(0);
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
                        emit_wasm_store(b, &elem_ty, off);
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
                emit_wasm_store(b, &elem_ty, 0);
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
                emit_wasm_load(b, &inst.ty, 0);
            }
            b.local_set(dst);
        }
        InstKind::VecElemRef { vec, index } => {
            b.local_get(get(*vec));
            b.local_get(get(*index));
            b.call(rt.vec_elem_ptr);
            load_unless_aggregate(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::SliceElemRef { slice, index } => {
            let IrType::Ref { inner, .. } = &inst.ty else { unreachable!("checked by the verifier") };
            let (elem_sz, _) = wasm_type_layout(ctx.module, inner);
            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_const(elem_sz as i32);
            b.local_get(get(*index));
            b.call(rt.slice_elem_ptr);
            load_unless_aggregate(b, &inst.ty);
            b.local_set(dst);
        }
        InstKind::VecCopy(src) => {
            let IrType::Vec(elem) = &inst.ty else { unreachable!("checked by the verifier") };
            let (elem_sz, _) = wasm_type_layout(ctx.module, elem);
            b.i32_const(elem_sz as i32);
            b.local_get(get(*src));
            b.i32_load(2, 4);
            b.i32_const(4); // capacity: the length, and at least 4
            b.i32_or();
            b.call(rt.vec_new);
            b.local_set(dst);
            b.local_get(dst);
            b.local_get(get(*src));
            b.i32_load(2, 4);
            b.i32_store(2, 4);
            b.local_get(dst);
            b.i32_load(2, 0);
            b.local_get(get(*src));
            b.i32_load(2, 0);
            b.local_get(get(*src));
            b.i32_load(2, 4);
            b.i32_const(elem_sz as i32);
            b.i32_mul();
            b.call(rt.mem_copy);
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
                emit_wasm_store(b, &elem_ty, 0);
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
                emit_wasm_load(b, &inner, 0);
                emit_wasm_store(b, &inner, payload_off);
            }
            b.end();
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }

        // Owned-Heap `Box<T>` (VELO-SPEC-021)
        InstKind::BoxNew(val) => {
            let inner_ty = match &inst.ty {
                IrType::Box(t) => t.as_ref().clone(),
                _ => IrType::Unit,
            };
            let (sz, _) = wasm_type_layout(ctx.module, &inner_ty);
            b.i32_const(sz as i32);
            b.call(rt.alloc);
            b.local_set(ctx.tmp_ptr);
            if inner_ty.is_aggregate() {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*val));
                b.i32_const(sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(ctx.tmp_ptr);
                b.local_get(get(*val));
                emit_wasm_store(b, &inner_ty, 0);
            }
            b.local_get(ctx.tmp_ptr);
            b.local_set(dst);
        }
        InstKind::BoxGet(boxed) => {
            if inst.ty.is_aggregate() {
                let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
                b.local_get(get(*boxed));
                b.i32_const(sz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(get(*boxed));
                emit_wasm_load(b, &inst.ty, 0);
            }
            b.local_set(dst);
        }
        InstKind::BoxAsRef(boxed) => {
            let inner_ty = match &inst.ty {
                IrType::Ref { inner, .. } => inner.as_ref().clone(),
                other => other.clone(),
            };
            if inner_ty.is_aggregate() {
                b.local_get(get(*boxed));
            } else {
                b.local_get(get(*boxed));
                emit_wasm_load(b, &inner_ty, 0);
            }
            b.local_set(dst);
        }
        InstKind::BoxSet { boxed, value } => {
            let val_ty = val_slots[value].1.clone();
            if val_ty.is_aggregate() {
                let (sz, _) = wasm_type_layout(ctx.module, &val_ty);
                b.local_get(get(*boxed));
                b.local_get(get(*value));
                b.i32_const(sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(get(*boxed));
                b.local_get(get(*value));
                emit_wasm_store(b, &val_ty, 0);
            }
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::VecSwap { vec, i, j } => {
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
            b.local_get(get(*vec));
            b.local_get(get(*i));
            b.call(rt.vec_elem_ptr);
            b.local_set(ctx.tmp_ptr);
            b.local_get(get(*vec));
            b.local_get(get(*j));
            b.call(rt.vec_elem_ptr);
            b.local_set(ctx.tmp_ptr2);
            emit_wasm_swap_ptrs(b, &elem_ty, elem_sz, ctx.tmp_ptr, ctx.tmp_ptr2, dst, ctx);
        }

        // Safe immutable & mutable slices (`&[T]` / `&mut [T]`, packed i64: low 32 = data_ptr, high 32 = len)
        InstKind::SliceFromVec { vec, start, end } => {
            let elem_ty = match &inst.ty {
                IrType::Slice(e) | IrType::MutSlice(e) => e.as_ref().clone(),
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
                IrType::Slice(e) | IrType::MutSlice(e) => e.as_ref().clone(),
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
                emit_wasm_load(b, &inst.ty, 0);
            }
            b.local_set(dst);
        }
        InstKind::SliceSet {
            slice,
            index,
            value,
        } => {
            let elem_ty = val_slots[value].1.clone();
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_const(elem_sz as i32);
            b.local_get(get(*index));
            b.call(rt.slice_elem_ptr);
            if elem_ty.is_aggregate() {
                b.local_get(get(*value));
                b.i32_const(elem_sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(get(*value));
                emit_wasm_store(b, &elem_ty, 0);
            }
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::SliceSwap { slice, i, j } => {
            let sty = &val_slots[slice].1;
            let elem_ty = match sty {
                IrType::MutSlice(e) | IrType::Slice(e) => e.as_ref().clone(),
                IrType::Ref { inner, .. } => match inner.as_ref() {
                    IrType::MutSlice(e) | IrType::Slice(e) => e.as_ref().clone(),
                    _ => IrType::Unit,
                },
                _ => IrType::Unit,
            };
            let (elem_sz, _) = wasm_type_layout(ctx.module, &elem_ty);
            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_const(elem_sz as i32);
            b.local_get(get(*i));
            b.call(rt.slice_elem_ptr);
            b.local_set(ctx.tmp_ptr);

            b.local_get(get(*slice));
            b.i32_wrap_i64();
            b.local_get(get(*slice));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_const(elem_sz as i32);
            b.local_get(get(*j));
            b.call(rt.slice_elem_ptr);
            b.local_set(ctx.tmp_ptr2);

            emit_wasm_swap_ptrs(b, &elem_ty, elem_sz, ctx.tmp_ptr, ctx.tmp_ptr2, dst, ctx);
        }
        InstKind::SliceAsImmut(s) => {
            b.local_get(get(*s));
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
                    emit_wasm_store(b, &fty, off);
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
                emit_wasm_load(b, &fty, off);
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
                emit_wasm_store(b, &inner, off);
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
                emit_wasm_load(b, &inner, off);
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
                    emit_wasm_store(b, &fty, off);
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
                emit_wasm_load(b, &fty, off);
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
            // A `Copy` payload stays in the `Result`: changing what was read must not change it.
            if inst.ty.is_aggregate()
                && ctx.module.is_type_copy(&inst.ty)
                && !ctx.owned_results.contains(res)
            {
                let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
                b.i32_const(sz as i32);
                b.call(rt.mem_clone);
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
            let region = ctx.regions.get(callee);
            if region.is_some() {
                b.global_get(rt.heap_global);
                b.local_set(ctx.region_mark);
            }
            for a in args {
                b.local_get(get(*a));
            }
            b.call(fn_map[callee]);
            let callee_fn = &ctx.module.functions[callee.0 as usize];
            if callee_fn.extern_abi.is_some() && callee_fn.return_type == IrType::Unit {
                b.i32_const(0);
            }
            b.local_set(dst);
            if let Some(helper) = region {
                wasm_region::emit_region_end(b, rt, ctx.region_mark, dst, *helper);
            }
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
        InstKind::IoEprintStr(v) => {
            b.local_get(get(*v));
            b.call(rt.m19.eprint_str);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::Sys { op, args } => {
            args.iter().for_each(|a| b.local_get(get(*a)));
            if *op != SysOp::StrBytes {
                b.call(rt.sys[*op as usize].unwrap());
            }
            if inst.ty == IrType::Unit {
                b.i32_const(0);
            }
            b.local_set(dst);
        }
        InstKind::FsReadBytes(path) => {
            b.local_get(get(*path));
            b.call(rt.m19.fs_read_bytes.unwrap());
            b.local_set(dst);
        }
        InstKind::FsWriteBytes { path, data } => {
            b.local_get(get(*path));
            b.local_get(get(*data));
            b.call(rt.m19.fs_write_bytes.unwrap());
            b.local_set(dst);
        }
        InstKind::FsExists(path) => {
            b.local_get(get(*path));
            b.call(rt.m19.fs_exists.unwrap());
            b.local_set(dst);
        }
        InstKind::IoReadLineBytes => {
            b.call(rt.m19.io_read_line_bytes.unwrap());
            b.local_set(dst);
        }
        InstKind::EnvArgs => {
            b.call(rt.m19.env_args.unwrap());
            b.local_set(dst);
        }
        InstKind::EnvVar(name) => {
            b.local_get(get(*name));
            b.call(rt.m19.env_var.unwrap());
            b.local_set(dst);
        }
        InstKind::ProcessExit(code) => {
            b.local_get(get(*code));
            b.i32_wrap_i64();
            b.call(rt.wasi_proc_exit);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::ClockNowMs => {
            b.call(rt.m19.clock_now_ms.unwrap());
            b.local_set(dst);
        }
        InstKind::CryptoRandomBytes(len) => {
            b.local_get(get(*len));
            b.call(rt.m19.crypto_random_bytes.unwrap());
            b.local_set(dst);
        }
        InstKind::UnsafeEffectBarrier => {
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::PtrNull => {
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::PtrOf(src) => {
            let deref = match &val_slots[src].1 {
                IrType::Ref { inner, .. } => inner.as_ref(),
                other => other,
            };
            b.local_get(get(*src));
            match deref {
                IrType::Vec(_) => b.i32_load(2, 0),
                IrType::Slice(_) | IrType::MutSlice(_) => b.i32_wrap_i64(),
                _ => {} // Box<T> already is the raw data pointer
            }
            b.local_set(dst);
        }
        InstKind::PtrIsNull(p) => {
            b.local_get(get(*p));
            b.i32_eqz();
            b.local_set(dst);
        }
        InstKind::PtrCastConst(p) => {
            b.local_get(get(*p));
            b.local_set(dst);
        }
        InstKind::PtrOffset { ptr, delta } => {
            let elem_ty = match &inst.ty {
                IrType::RawPtr { inner, .. } => inner.as_ref(),
                other => other,
            };
            let (sz, al) = wasm_type_layout(ctx.module, elem_ty);
            let stride = align_up(sz, al) as i32;
            b.local_get(get(*ptr));
            b.local_get(get(*delta));
            b.i32_wrap_i64();
            b.i32_const(stride);
            b.i32_mul();
            b.i32_add();
            b.local_set(dst);
        }
        InstKind::PtrRead(ptr) => {
            if inst.ty.is_aggregate() {
                let (sz, _) = wasm_type_layout(ctx.module, &inst.ty);
                b.local_get(get(*ptr));
                b.i32_const(sz as i32);
                b.call(rt.mem_clone);
            } else {
                b.local_get(get(*ptr));
                emit_wasm_load(b, &inst.ty, 0);
            }
            b.local_set(dst);
        }
        InstKind::PtrWrite { ptr, value } => {
            let val_ty = val_slots[value].1.clone();
            if val_ty.is_aggregate() {
                let (sz, _) = wasm_type_layout(ctx.module, &val_ty);
                b.local_get(get(*ptr));
                b.local_get(get(*value));
                b.i32_const(sz as i32);
                b.call(rt.mem_copy);
            } else {
                b.local_get(get(*ptr));
                b.local_get(get(*value));
                emit_wasm_store(b, &val_ty, 0);
            }
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::ArenaNew(cap) => {
            b.local_get(get(*cap));
            b.call(rt.m20.arena_new);
            b.local_set(dst);
        }
        InstKind::ArenaCap(a) => {
            b.local_get(get(*a));
            b.i32_load(2, 4);
            b.i64_extend_i32_u();
            b.local_set(dst);
        }
        InstKind::ArenaUsed(a) => {
            b.local_get(get(*a));
            b.i32_load(2, 8);
            b.i64_extend_i32_u();
            b.local_set(dst);
        }
        InstKind::ArenaReset { arena, zeroize } => {
            b.local_get(get(*arena));
            b.i32_const(if *zeroize { 1 } else { 0 });
            b.call(rt.m20.arena_reset);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::ArenaAllocBytes { arena, size, align } => {
            b.local_get(get(*arena));
            b.local_get(get(*size));
            b.local_get(get(*align));
            b.call(rt.m20.arena_alloc_bytes);
            b.local_set(dst);
        }
        InstKind::ArenaAllocRaw { arena, size, align } => {
            b.local_get(get(*arena));
            b.local_get(get(*size));
            b.local_get(get(*align));
            b.call(rt.m20.arena_alloc_raw);
            b.local_set(dst);
        }
        InstKind::CryptoZeroize(buf) => {
            b.local_get(get(*buf));
            b.i32_wrap_i64();
            b.local_get(get(*buf));
            b.i64_const(32);
            b.i64_shr_u();
            b.i32_wrap_i64();
            b.call(rt.m20.crypto_zeroize);
            b.i32_const(0);
            b.local_set(dst);
        }
        InstKind::CryptoCtEq { a, b: rhs } => {
            b.local_get(get(*a));
            b.local_get(get(*rhs));
            b.call(rt.m20.crypto_ct_eq);
            b.local_set(dst);
        }
        InstKind::CryptoCtSelect { choice, a, b: rhs } => {
            b.local_get(get(*choice));
            b.local_get(get(*a));
            b.local_get(get(*rhs));
            b.call(rt.m20.crypto_ct_select);
            b.local_set(dst);
        }
        InstKind::ToStr(v) => {
            let (vslot, vty) = &val_slots[v];
            b.local_get(*vslot);
            match vty {
                IrType::Bool => b.call(rt.bool_to_str),
                IrType::Decimal => {
                    b.call(rt.fmt_dec);
                    b.call(rt.fmt_to_str);
                }
                _ => {
                    b.call(if vty.is_signed_int() { rt.fmt_i64 } else { rt.fmt_u64 });
                    b.call(rt.fmt_to_str);
                }
            }
            b.local_set(dst);
        }
        InstKind::PrintInt(v) => {
            let (vslot, vty) = &val_slots[v];
            b.local_get(*vslot);
            if vty.is_signed_int() {
                b.call(rt.print_i64);
            } else {
                b.call(rt.print_u64);
            }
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
