//! Acceptance Tests AT-01, AT-03, AT-13: CLI Toolchain, Examples Execution, and VELO IR Verifier.

use std::path::PathBuf;
use std::process::Command;
use velo_ir::{
    BasicBlock, BlockId, FuncId, InstKind, Instruction, IrFunction, IrModule, IrType, Terminator,
    VELO_IR_VERSION, ValueId, verify_module,
};
use velo_span::Span;

fn velo_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/debug/velo")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn at_01_velo_doctor_reports_toolchain_and_abi() {
    let out = Command::new(velo_bin())
        .arg("doctor")
        .output()
        .expect("run velo doctor");
    assert!(
        out.status.success(),
        "velo doctor failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))));
    assert!(stdout.contains("0x00000400"));
    assert!(stdout.contains("wasmtime"));
}

#[test]
fn at_03_hello_decimal_and_money_examples_run_end_to_end() {
    let root = repo_root();

    let hello = Command::new(velo_bin())
        .args(["run", root.join("examples/hello.velo").to_str().unwrap()])
        .output()
        .expect("run hello.velo");
    assert!(hello.status.success());
    assert_eq!(String::from_utf8_lossy(&hello.stdout), "Hello from VELO\n");

    let dec = Command::new(velo_bin())
        .args([
            "run",
            "--opt-level",
            "0",
            root.join("examples/decimal_exact.velo").to_str().unwrap(),
        ])
        .output()
        .expect("run decimal_exact.velo");
    assert!(dec.status.success());
    assert_eq!(String::from_utf8_lossy(&dec.stdout), "0.3\n0.33\n");

    let money = Command::new(velo_bin())
        .args(["run", root.join("examples/money_safety.velo").to_str().unwrap()])
        .output()
        .expect("run money_safety.velo");
    assert!(money.status.success());
    assert_eq!(String::from_utf8_lossy(&money.stdout), "21.70\n");

    let web_src = root.join("examples/web/invoice.velo");
    let web_run = Command::new(velo_bin())
        .args(["run", web_src.to_str().unwrap()])
        .output()
        .expect("run examples/web/invoice.velo");
    assert!(
        web_run.status.success(),
        "invoice.velo failed: {}",
        String::from_utf8_lossy(&web_run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&web_run.stdout),
        "59.97\n10.79\n70.76\n23.59\n265.35\n65.10\n0.3\n"
    );

    let tmp_wasm = std::env::temp_dir().join("velo_web_invoice_export_test.wasm");
    let web_build = Command::new(velo_bin())
        .args([
            "build",
            web_src.to_str().unwrap(),
            "-o",
            tmp_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("build examples/web/invoice.velo");
    assert!(
        web_build.status.success(),
        "build invoice.velo failed: {}",
        String::from_utf8_lossy(&web_build.stderr)
    );
    let wasm_bytes = std::fs::read(&tmp_wasm).expect("read compiled invoice wasm");
    assert!(wasm_bytes.starts_with(b"\0asm"), "invalid wasm header");
    assert!(
        wasm_bytes
            .windows(b"calculate_invoice".len())
            .any(|w| w == b"calculate_invoice"),
        "pub fn calculate_invoice must be exported in WASM binary"
    );
    let _ = std::fs::remove_file(&tmp_wasm);
}

#[test]
fn at_13_velo_ir_verifier_rejects_corrupted_ir() {
    // 1. Bad IR version
    let mut bad_ver = IrModule {
        ir_version: (9, 9, 9),
        name: "bad_ver".into(),
        strings: vec![],
        structs: vec![],
        enums: vec![],
        extern_functions: vec![],
        functions: vec![],
        entry: None,
    };
    assert!(verify_module(&bad_ver).is_err());

    // 2. Return type mismatch + use-before-def + float fed into DecAdd
    bad_ver.ir_version = VELO_IR_VERSION;
    bad_ver.functions.push(IrFunction {
        id: FuncId(0),
        is_pub: false,
        extern_abi: None,
        link_name: None,
        name: "corrupt".into(),
        params: vec![],
        return_type: IrType::Decimal,
        effects: vec![],
        locals: vec![],
        blocks: vec![BasicBlock {
            id: BlockId(0),
            instructions: vec![
                Instruction {
                    result: ValueId(0),
                    ty: IrType::F64,
                    kind: InstKind::ConstFloat64(0),
                    span: Span::DUMMY,
                },
                Instruction {
                    result: ValueId(1),
                    ty: IrType::Decimal,
                    kind: InstKind::DecAdd(ValueId(0), ValueId(99)),
                    span: Span::DUMMY,
                },
            ],
            terminator: Some(Terminator::Return(ValueId(0))),
        }],
    });
    let errs = verify_module(&bad_ver).unwrap_err();
    assert!(errs.len() >= 3);
}
