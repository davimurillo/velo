# VELO-SPEC-005: VELO Intermediate Representation (VELO IR v0.1)

- **ID:** `VELO-SPEC-005`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-SPEC-003`, `VELO-SPEC-004`, `VELO-ADR-002`

## 1. Propósito y Propiedades

VELO IR es una representación intermedia tipada en forma **SSA + CFG** (Static Single Assignment sobre grafos de bloques básicos) independiente de cualquier backend (WASM, LLVM u otros).

- **Versionado explícito:** Todo módulo IR declara `ir_version = (0, 1, 0)`.
- **Decimales de primera clase:** Los valores `Decimal` y `Decimal<P,S>` son tipos nativos de la IR con instrucciones dedicadas (`DecConst`, `DecAdd`, `DecSub`, `DecMul`, `DecDivExact`, `DecDivRound`, `DecRound`, `DecCmp`, `DecEq`, `DecToString`). Nunca se bajan a `F64`.
- **Efectos de primera clase:** Cada función IR preserva la lista explícita de efectos declarados (`effects: Vec<String>`).
- **Orden de evaluación preservado:** El lowering AST → IR emite cada subexpresión estrictamente de izquierda a derecha antes de emitir la operación que consume los resultados.

## 2. Estructura del Módulo IR

```text
IrModule {
    ir_version: (u16, u16, u16),
    name: String,
    strings: Vec<String>,           // Pool inmutable de cadenas UTF-8
    functions: Vec<IrFunction>,
    entry: Option<FuncId>,
}

IrFunction {
    id: FuncId,
    name: String,
    params: Vec<(String, IrType)>,
    return_type: IrType,
    effects: Vec<String>,
    locals: Vec<IrLocal>,           // Slots para variables mutables y estructuras
    blocks: Vec<BasicBlock>,        // bb0 es siempre el bloque de entrada
}
```

## 3. Instrucciones Núcleo v0.1

| Categoría | Instrucciones |
|---|---|
| Constantes | `ConstUnit`, `ConstBool(bool)`, `ConstInt(i64, IrType)`, `ConstFloat(f64, IrType)`, `ConstDecimal(Decimal128)`, `ConstString(StringId)` |
| Memoria local | `LocalGet(LocalId)`, `LocalSet(LocalId, ValueId)` |
| Enteros | `IntAdd`, `IntSub`, `IntMul`, `IntDiv`, `IntRem`, `IntNeg`, `IntCmp(CmpOp)` |
| Decimales exactos | `DecAdd`, `DecSub`, `DecMul`, `DecDivExact`, `DecDivRound(scale, mode)`, `DecRound(scale, mode)`, `DecNeg`, `DecCmp(CmpOp)`, `DecToString` |
| Lógicos | `BoolNot`, `BoolAnd`, `BoolOr` |
| `Result` / `Option` | `MakeOk(val)`, `MakeErr(val)`, `IsOk(res)`, `UnwrapOk(res)`, `UnwrapErr(res)` |
| Financieros | `MakeMoney(currency_id, dec)`, `MoneyAmount(money)` |
| Llamadas y E/S | `Call(FuncId, Vec<ValueId>)`, `PrintStr(ValueId)`, `PrintInt(ValueId)`, `PrintDec(ValueId)`, `PrintBool(ValueId)`, `Assert(ValueId, Option<StringId>)` |
| Terminadores | `Return(ValueId)`, `Jump(BlockId)`, `Branch { cond, then_bb, else_bb }`, `Trap(AbiStatus)` |

## 4. Invariantes del Verificador Obligatorio (`velo_ir::verify`)

Antes de ejecutar cualquier optimizador o backend (`codegen`), `verify_module` debe comprobar:
1. Versión de IR compatible `(0, 1, 0)`.
2. Cada función tiene al menos un bloque básico (`bb0`).
3. Todo bloque básico finaliza con un terminador válido cuyos destinos `BlockId` existen en la función.
4. Todo `ValueId` referenciado fue definido previamente (propiedad SSA y alcance de definición).
5. Todo `LocalId`, `FuncId` y `StringId` existe en las tablas del módulo.
6. Los tipos de los operandos coinciden exactamente con los tipos esperados por cada instrucción (cero coerciones implícitas en IR).
7. El tipo de `Return(v)` coincide exactamente con `func.return_type`.
8. Las instrucciones decimales reciben únicamente operandos `Decimal` / `DecimalFixed` (jamás `F32`/`F64`).
