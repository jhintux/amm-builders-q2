# AMM Builders Q2

A Solana constant-product automated market maker (AMM) for a **base / quote** token pair. Liquidity lives in program-owned vaults; LPs hold an **LP mint** that represents a pro-rata share of both reserves.

The pool invariant is the familiar **\(X \cdot Y = k\)**, where \(X\) and \(Y\) are the base and quote vault balances. Swaps move along that curve: adding \(X_o\) of the input asset and removing \(Y_o\) of the output asset keeps the product fixed (up to rounding). A **fee** (basis points) is applied on the input side before the swap math runs, so the effective deposit into the pool is smaller than the user’s gross `amount_in`.

All on-chain amounts use **integer floor division** (`u64` / `U128`); formulas below use real arithmetic for clarity.

---

## Core invariant

\[
X \cdot Y = k
\]

After a swap that adds effective input \(X_o\) and removes output \(Y_o\) (base → quote example):

\[
(X + X_o)(Y - Y_o) = k = X \cdot Y
\]

Solving for output (with \(X_o\) = input after fee):

\[
Y_o = \frac{Y \cdot X_o}{X + X_o}
\]

The program implements the same expression for either direction, using `reserve_in` / `reserve_out` for the active side.

---

## Instructions

### `initialize`

Creates the pool config, LP mint, and vaults, seeds the pool with the creator’s tokens, and mints the first LP tokens.

| Parameter | Role |
|-----------|------|
| `init_base_amount` | Initial base deposit \(X_0\) |
| `init_quote_amount` | Initial quote deposit \(Y_0\) |
| `fee` | Swap fee in basis points; must be `< 10_000` (100%) |

**Initial LP mint**

\[
L_0 = \left\lfloor \sqrt{X_0 \cdot Y_0} \right\rfloor - 10^{d_{\text{lp}}}
\]

where \(d_{\text{lp}} = 6\) (LP mint decimals). The subtracted term locks a small amount of LP supply that is never redeemable (common “minimum liquidity” pattern).

The creator receives \(L_0\) LP tokens; reserves become \(X_0\) and \(Y_0\).

---

### `deposit`

Adds liquidity at the **current pool ratio**. The user specifies one side (`fixed_side`) and an `amount_in`; the other side is computed proportionally.

Let \(S\) = LP supply, \(X\) / \(Y\) = vault reserves.

**Proportional leg** (example: fixed base, `amount_in` = \( \Delta X_{\text{req}} \)):

\[
\Delta Y_{\text{req}} = \left\lfloor \frac{\Delta X_{\text{req}} \cdot Y}{X} \right\rfloor
\]

(Symmetric formula if the quote side is fixed.)

**LP credited** (take the binding side so the deposit does not skew the ratio):

\[
L_{\text{base}} = \left\lfloor \frac{\Delta X_{\text{req}} \cdot S}{X} \right\rfloor,\quad
L_{\text{quote}} = \left\lfloor \frac{\Delta Y_{\text{req}} \cdot S}{Y} \right\rfloor
\]

\[
L = \min(L_{\text{base}}, L_{\text{quote}})
\]

**Tokens actually transferred** (aligned to \(L\)):

\[
\Delta X = \left\lfloor \frac{L \cdot X}{S} \right\rfloor,\quad
\Delta Y = \left\lfloor \frac{L \cdot Y}{S} \right\rfloor
\]

The user must satisfy slippage bounds: `max_amount` on the computed leg and `min_lp_amount` on \(L\).

---

### `withdraw`

Burns LP and returns base and quote pro-rata to current reserves.

\[
\Delta X = \left\lfloor \frac{L \cdot X}{S} \right\rfloor,\quad
\Delta Y = \left\lfloor \frac{L \cdot Y}{S} \right\rfloor
\]

where \(L\) = `lp_amount` burned. Slippage: `min_base_amount` / `min_quote_amount`.

---

### `swap`

Trades along \(X \cdot Y = k\) with fee on input. `direction` selects base → quote or quote → base.

Let `fee` \(= f\) in basis points (e.g. `30` → 0.30%). Gross input \(A_{\text{in}}\), reserves \(R_{\text{in}}\), \(R_{\text{out}}\).

**Effective input** (fee retained in the pool via reduced effective deposit):

\[
A_{\text{eff}} = \left\lfloor \frac{A_{\text{in}} \cdot (10\,000 - f)}{10\,000} \right\rfloor
\]

**Output** (constant product, same as \((R_{\text{in}} + A_{\text{eff}})(R_{\text{out}} - A_{\text{out}}) = R_{\text{in}} R_{\text{out}}\)):

\[
A_{\text{out}} = \left\lfloor \frac{R_{\text{out}} \cdot A_{\text{eff}}}{R_{\text{in}} + A_{\text{eff}}} \right\rfloor
\]

The user sets `min_amount_out` for slippage protection. The pool must not be empty (`EmptyReserve`) or locked.

**Example** (equal reserves 1000 / 1000, swap 100 base in, 0% fee):  
\(A_{\text{out}} = \lfloor 1000 \cdot 100 / (1000 + 100) \rfloor = 90\).

With 1% fee (`fee = 100`): \(A_{\text{eff}} = 99\), same formula → 90 out.

---

## Pool state

| Field | Meaning |
|-------|---------|
| `fee` | Swap fee, basis points (0–9999) |
| `locked` | When `true`, deposits / withdraws / swaps fail |
| `seed` | PDA seed for config and LP mint |

---

## Build & test

```bash
anchor build
cargo test --features idl-build
```

Program ID: `5TUw4ygwTkfZwSjhFonvj8haz4DuQd5vCFhJBHnYmmpc` (see `declare_id!` in `programs/amm-builders-q2/src/lib.rs`).

## Tests running

![Tests running](assets/image.png)