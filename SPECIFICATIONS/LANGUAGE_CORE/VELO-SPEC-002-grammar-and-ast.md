# VELO-SPEC-002: Gramática Formal (EBNF) y AST del Núcleo

- **ID:** `VELO-SPEC-002`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-SPEC-001`, `VELO-ADR-004`

## 1. Gramática Formal EBNF (Núcleo v0.1)

```ebnf
Program       = { Item | Newline | ";" } EOF ;

Item          = [ "pub" ] ( FnDecl | StructDecl | EnumDecl | ConstDecl | TypeAlias ) ;

FnDecl        = "fn" Ident [ TypeParams ] "(" [ ParamList ] ")"
                [ "->" TypeExpr ] [ EffectsClause ] Block ;

TypeParams    = "<" Ident { "," Ident } [ "," ] ">" ;
ParamList     = Param { "," Param } [ "," ] ;
Param         = Ident ":" TypeExpr ;
EffectsClause = "effects" "[" [ EffectPath { "," EffectPath } [ "," ] ] "]" ;
EffectPath    = Ident { "." Ident } ;

StructDecl    = "struct" Ident [ TypeParams ] "{" { FieldDecl StmtSep } "}" ;
FieldDecl     = [ "pub" ] Ident ":" TypeExpr ;

EnumDecl      = "enum" Ident [ TypeParams ] "{" { VariantDecl StmtSep } "}" ;
VariantDecl   = Ident [ "(" [ TypeExpr { "," TypeExpr } ] ")" ] ;

ConstDecl     = "const" Ident ":" TypeExpr "=" Expr ;
TypeAlias     = "type" Ident [ TypeParams ] "=" TypeExpr ;

TypeExpr      = "&" [ "mut" ] TypeExpr
              | "(" [ TypeExpr { "," TypeExpr } ] ")"
              | Path [ "<" TypeArg { "," TypeArg } ">" ] ;
TypeArg       = TypeExpr | IntLiteral ;
Path          = Ident { "::" Ident } ;

Block         = "{" { Stmt } [ Expr ] "}" ;

Stmt          = LetStmt
              | ReturnStmt
              | DiscardStmt
              | AssertStmt
              | IfStmt
              | WhileStmt
              | BreakStmt
              | ContinueStmt
              | AssignOrExprStmt ;

LetStmt       = "let" [ "mut" ] ( Ident | "_" ) [ ":" TypeExpr ] "=" Expr StmtEnd ;
ReturnStmt    = "return" [ Expr ] StmtEnd ;
DiscardStmt   = "discard" ( "(" Expr ")" | Expr ) StmtEnd ;
AssertStmt    = "assert" "(" Expr [ "," Expr ] ")" StmtEnd ;
WhileStmt     = "while" Expr Block ;
BreakStmt     = "break" StmtEnd ;
ContinueStmt  = "continue" StmtEnd ;
AssignOrExprStmt = Expr [ "=" Expr ] StmtEnd ;

StmtEnd       = Newline | ";" | (? before "}" or EOF ?) ;
```

## 2. Precedencia de Expresiones (Pratt Parsing, mayor número = mayor prioridad)

| Nivel | Operadores | Asociatividad |
|---|---|---|
| 1 | `\|\|` | Izquierda |
| 2 | `&&` | Izquierda |
| 3 | `==`, `!=` | No asociativo / Izquierda |
| 4 | `<`, `<=`, `>`, `>=` | No asociativo / Izquierda |
| 5 | `+`, `-` | Izquierda |
| 6 | `*`, `/`, `%` | Izquierda |
| 7 | Prefijos: `-`, `!`, `&`, `&mut` | Derecha (prefijo) |
| 8 | Postfijos: `f(args)`, `x.m(args)`, `x.field`, `expr?` | Izquierda |
| 9 | Primarios: literales, `()`, identificadores, rutas `A::B`, `(expr)`, `if`, bloques | Átomo |

## 3. Reglas de Terminación por Nueva Línea

Un token `Newline` termina una sentencia salvo cuando:
1. Está dentro de paréntesis `(...)` o corchetes `[...]`.
2. Inmediatamente precede a `{` o `else` o `.`.
3. Inmediatamente sigue a un operador binario, `,`, `=`, `->`, `:` o `{`.

## 4. Contrato del AST (`velo-ast`)

- Cada nodo contiene un `NodeId(u32)` único por unidad de compilación y un `Span` exacto de bytes UTF-8.
- Los literales decimales se representan como `Literal::Decimal(String)` preservando su forma exacta.
- El parser implementa **recuperación de errores** sincronizando en `Newline`, `;`, `}` o palabras clave de ítem (`fn`, `struct`, `enum`, `const`, `type`) para reportar múltiples errores sin abortar tras el primero.
