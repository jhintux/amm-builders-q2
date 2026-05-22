use ::amm_builders_q2::math::{Calculator, U128};
use anchor_litesvm::{AnchorContext, AnchorLiteSVM, AssertionHelpers, Signer};
use litesvm_token::{
    get_spl_account,
    spl_token::state::{Account as TokenAccount, Mint},
    CreateAssociatedTokenAccount, CreateMint, MintTo,
};
use litesvm_utils::{LiteSVM, TestHelpers};
use solana_sdk::{
    pubkey::Pubkey,
    signature::{read_keypair_file, Keypair},
};
use spl_associated_token_account::get_associated_token_address;
use spl_token::native_mint::DECIMALS;

anchor_lang::declare_program!(amm_builders_q2);

/// LP mint decimals set in `Initialize` (`mint::decimals = 6`).
const LP_DECIMALS: u8 = 6;
const MIN_LP_RAW: u64 = 10u64.pow(LP_DECIMALS as u32);
const SOL_AIRDROP: u64 = 10_000_000_000;

fn assert_anchor_err(result: &anchor_litesvm::TransactionResult, name: &str) {
    result.assert_failure();
    result.assert_anchor_error(name);
}

struct PoolSetup {
    seed: u64,
    config: Pubkey,
    lp_mint: Pubkey,
    base_mint: Pubkey,
    quote_mint: Pubkey,
    base_vault: Pubkey,
    quote_vault: Pubkey,
    user_base: Pubkey,
    user_quote: Pubkey,
    user_lp: Pubkey,
    init_base: u64,
    init_quote: u64,
    fee: u16,
}

struct TokenBalances {
    base_vault: u64,
    quote_vault: u64,
    user_base: u64,
    user_quote: u64,
    user_lp: u64,
    lp_supply: u64,
}

fn setup_svm() -> AnchorContext {
    let program_keypair = read_keypair_file("target/deploy/amm_builders_q2-keypair.json")
        .expect("Failed to read program keypair");

    AnchorLiteSVM::build_with_program(
        program_keypair.pubkey(),
        include_bytes!("../target/deploy/amm_builders_q2.so"),
    )
}

fn create_and_mint(svm: &mut LiteSVM, user: &Keypair, amount: u64) -> (Pubkey, Pubkey) {
    let mint = CreateMint::new(svm, user)
        .authority(&user.pubkey())
        .decimals(DECIMALS)
        .send()
        .unwrap();

    let ata = CreateAssociatedTokenAccount::new(svm, user, &mint)
        .owner(&user.pubkey())
        .send()
        .unwrap();

    MintTo::new(svm, user, &mint, &ata, amount).send().unwrap();

    (mint, ata)
}

/// Mirrors on-chain init LP: `floor(sqrt(base * quote)) - 10^lp_decimals`.
fn client_initial_lp_amount(base_amount: u64, quote_amount: u64) -> u64 {
    let liquidity = Calculator::to_u64(
        U128::from(quote_amount)
            .checked_mul(U128::from(base_amount))
            .unwrap()
            .integer_sqrt()
            .as_u128(),
    )
    .unwrap();
    liquidity
        .checked_sub(MIN_LP_RAW)
        .expect("liquidity must exceed minimum LP lock")
}

/// Client-side deposit preview (same steps as `Deposit::deposit`).
fn client_deposit_preview(
    fixed_side: amm_builders_q2::types::FixedSide,
    amount_in: u64,
    base_reserve: u64,
    quote_reserve: u64,
    lp_supply: u64,
) -> (u64, u64, u64) {
    let (base_amount, quote_amount) = match fixed_side {
        amm_builders_q2::types::FixedSide::Base => {
            let quote_amount =
                Calculator::proportional_amount(amount_in, base_reserve, quote_reserve).unwrap();
            (amount_in, quote_amount)
        }
        amm_builders_q2::types::FixedSide::Quote => {
            let base_amount =
                Calculator::proportional_amount(amount_in, quote_reserve, base_reserve).unwrap();
            (base_amount, amount_in)
        }
    };

    let lp_from_base =
        Calculator::liquidity_from_amount(base_amount, base_reserve, lp_supply).unwrap();
    let lp_from_quote =
        Calculator::liquidity_from_amount(quote_amount, quote_reserve, lp_supply).unwrap();
    let lp_amount = lp_from_base.min(lp_from_quote);

    let base_amount =
        Calculator::amount_from_liquidity(lp_amount, base_reserve, lp_supply).unwrap();
    let quote_amount =
        Calculator::amount_from_liquidity(lp_amount, quote_reserve, lp_supply).unwrap();

    (base_amount, quote_amount, lp_amount)
}

fn client_withdraw_preview(
    lp_amount: u64,
    base_reserve: u64,
    quote_reserve: u64,
    lp_supply: u64,
) -> (u64, u64) {
    let base_amount =
        Calculator::amount_from_liquidity(lp_amount, base_reserve, lp_supply).unwrap();
    let quote_amount =
        Calculator::amount_from_liquidity(lp_amount, quote_reserve, lp_supply).unwrap();
    (base_amount, quote_amount)
}

fn token_balance(svm: &LiteSVM, token_account: &Pubkey) -> u64 {
    let account: TokenAccount = get_spl_account::<TokenAccount>(svm, token_account)
        .unwrap_or_else(|_| panic!("Token account {token_account} not found"));
    account.amount
}

fn mint_supply(svm: &LiteSVM, mint: &Pubkey) -> u64 {
    let account = get_spl_account::<Mint>(svm, mint)
        .unwrap_or_else(|_| panic!("Mint {mint} not found"));
    account.supply
}

fn read_balances(ctx: &AnchorContext, pool: &PoolSetup) -> TokenBalances {
    TokenBalances {
        base_vault: token_balance(&ctx.svm, &pool.base_vault),
        quote_vault: token_balance(&ctx.svm, &pool.quote_vault),
        user_base: token_balance(&ctx.svm, &pool.user_base),
        user_quote: token_balance(&ctx.svm, &pool.user_quote),
        user_lp: token_balance(&ctx.svm, &pool.user_lp),
        lp_supply: mint_supply(&ctx.svm, &pool.lp_mint),
    }
}

fn pool_accounts(
    ctx: &AnchorContext,
    user: &Pubkey,
    seed: u64,
    base_mint: Pubkey,
    quote_mint: Pubkey,
    user_base: Pubkey,
    user_quote: Pubkey,
) -> PoolSetup {
    let config = ctx
        .svm
        .get_pda(&[b"config", &seed.to_le_bytes()], &ctx.program_id);
    let lp_mint = ctx
        .svm
        .get_pda(&[b"lp_mint", &seed.to_le_bytes()], &ctx.program_id);
    PoolSetup {
        seed,
        config,
        lp_mint,
        base_mint,
        quote_mint,
        base_vault: get_associated_token_address(&config, &base_mint),
        quote_vault: get_associated_token_address(&config, &quote_mint),
        user_base,
        user_quote,
        user_lp: get_associated_token_address(user, &lp_mint),
        init_base: 0,
        init_quote: 0,
        fee: 0,
    }
}

fn execute_initialize(
    ctx: &mut AnchorContext,
    user: &Keypair,
    pool: &PoolSetup,
    init_base_amount: u64,
    init_quote_amount: u64,
    fee: u16,
) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Initialize {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Initialize {
            seed: pool.seed,
            init_base_amount,
            init_quote_amount,
            fee,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[user])
        .unwrap()
        .assert_success();
}

fn initialize_pool(
    ctx: &mut AnchorContext,
    user: &Keypair,
    seed: u64,
    base_mint: Pubkey,
    quote_mint: Pubkey,
    user_base: Pubkey,
    user_quote: Pubkey,
    init_base: u64,
    init_quote: u64,
    fee: u16,
) -> PoolSetup {
    let mut pool = pool_accounts(
        ctx,
        &user.pubkey(),
        seed,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
    );
    pool.init_base = init_base;
    pool.init_quote = init_quote;
    pool.fee = fee;
    execute_initialize(ctx, user, &pool, init_base, init_quote, fee);
    pool
}

fn execute_deposit(
    ctx: &mut AnchorContext,
    user: &Keypair,
    pool: &PoolSetup,
    fixed_side: amm_builders_q2::types::FixedSide,
    amount_in: u64,
    max_amount: u64,
    min_lp_amount: u64,
) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Deposit {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Deposit {
            fixed_side,
            amount_in,
            max_amount,
            min_lp_amount,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[user])
        .unwrap()
        .assert_success();
}

fn execute_withdraw(
    ctx: &mut AnchorContext,
    user: &Keypair,
    pool: &PoolSetup,
    lp_amount: u64,
    min_base_amount: u64,
    min_quote_amount: u64,
) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Withdraw {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Withdraw {
            lp_amount,
            min_base_amount,
            min_quote_amount,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[user])
        .unwrap()
        .assert_success();
}

fn execute_swap(
    ctx: &mut AnchorContext,
    user: &Keypair,
    pool: &PoolSetup,
    direction: amm_builders_q2::types::Direction,
    amount_in: u64,
    min_amount_out: u64,
) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Swap {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Swap {
            direction,
            amount_in,
            min_amount_out,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[user])
        .unwrap()
        .assert_success();
}

fn execute_lock(ctx: &mut AnchorContext, authority: &Keypair, pool: &PoolSetup) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Lock {
            authority: authority.pubkey(),
            config: pool.config,
        })
        .args(amm_builders_q2::client::args::Lock {})
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[authority])
        .unwrap()
        .assert_success();
}

fn execute_unlock(ctx: &mut AnchorContext, authority: &Keypair, pool: &PoolSetup) {
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Unlock {
            authority: authority.pubkey(),
            config: pool.config,
        })
        .args(amm_builders_q2::client::args::Unlock {})
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[authority])
        .unwrap()
        .assert_success();
}

fn funded_user(
    ctx: &mut AnchorContext,
    token_amount: u64,
) -> (Keypair, Pubkey, Pubkey, Pubkey, Pubkey) {
    let user = Keypair::new();
    ctx.airdrop(&user.pubkey(), SOL_AIRDROP).unwrap();
    let (base_mint, user_base) = create_and_mint(&mut ctx.svm, &user, token_amount);
    let (quote_mint, user_quote) = create_and_mint(&mut ctx.svm, &user, token_amount);
    (user, base_mint, quote_mint, user_base, user_quote)
}

// --- Initialize ---

#[test]
fn initialize_sets_config_and_vault_balances() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let init_base = 1_000_000_000;
    let init_quote = 1_000_000_000;
    let seed = 1;
    let pool = initialize_pool(
        &mut ctx, &user, seed, base_mint, quote_mint, user_base, user_quote, init_base, init_quote,
        30,
    );

    let config: amm_builders_q2::accounts::Config = ctx.get_account(&pool.config).unwrap();
    assert_eq!(config.seed, seed);
    assert_eq!(config.base_mint, base_mint);
    assert_eq!(config.quote_mint, quote_mint);
    assert_eq!(config.lp_mint, pool.lp_mint);
    assert_eq!(config.authority, Some(user.pubkey()));
    assert_eq!(config.locked, false);
    assert_eq!(config.fee, 30);

    let expected_lp = client_initial_lp_amount(init_base, init_quote);
    ctx.svm.assert_token_balance(&pool.base_vault, init_base);
    ctx.svm.assert_token_balance(&pool.quote_vault, init_quote);
    ctx.svm
        .assert_token_balance(&pool.user_base, 2_000_000_000 - init_base);
    ctx.svm
        .assert_token_balance(&pool.user_quote, 2_000_000_000 - init_quote);
    ctx.svm.assert_token_balance(&pool.user_lp, expected_lp);
    ctx.svm.assert_mint_supply(&pool.lp_mint, expected_lp);
}

#[test]
fn initialize_rejects_liquidity_below_minimum() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 10_000_000);

    let pool = pool_accounts(
        &ctx,
        &user.pubkey(),
        10,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
    );
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Initialize {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Initialize {
            seed: pool.seed,
            init_base_amount: 1_000,
            init_quote_amount: 1_000,
            fee: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "InitLpAmountTooLess",
    );
}

#[test]
fn initialize_rejects_invalid_fee() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = pool_accounts(
        &ctx,
        &user.pubkey(),
        11,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
    );
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Initialize {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Initialize {
            seed: pool.seed,
            init_base_amount: 1_000_000_000,
            init_quote_amount: 1_000_000_000,
            fee: 10_000,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "InvalidFee",
    );
}

#[test]
fn initialize_fails_when_reusing_seed() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let seed = 12;
    let _ = initialize_pool(
        &mut ctx,
        &user,
        seed,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let pool = pool_accounts(
        &ctx,
        &user.pubkey(),
        seed,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
    );
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Initialize {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Initialize {
            seed,
            init_base_amount: 1,
            init_quote_amount: 1,
            fee: 0,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[&user])
        .unwrap()
        .assert_failure();
}

// --- Swap ---

#[test]
fn swap_base_to_quote_matches_client_quote() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        20,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 100_000_000;
    let expected_out =
        Calculator::swap_output(amount_in, 0, before.base_vault, before.quote_vault).unwrap();

    execute_swap(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::Direction::BaseToQuote,
        amount_in,
        expected_out,
    );

    let after = read_balances(&ctx, &pool);
    assert_eq!(after.base_vault, before.base_vault + amount_in);
    assert_eq!(after.quote_vault, before.quote_vault - expected_out);
    assert_eq!(after.user_base, before.user_base - amount_in);
    assert_eq!(after.user_quote, before.user_quote + expected_out);
    assert_eq!(after.lp_supply, before.lp_supply);
}

#[test]
fn swap_quote_to_base_with_fee_matches_client_quote() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let fee = 100; // 1%
    let pool = initialize_pool(
        &mut ctx,
        &user,
        21,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        fee,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 50_000_000;
    let expected_out =
        Calculator::swap_output(amount_in, fee, before.quote_vault, before.base_vault).unwrap();

    execute_swap(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::Direction::QuoteToBase,
        amount_in,
        expected_out,
    );

    let after = read_balances(&ctx, &pool);
    assert_eq!(after.quote_vault, before.quote_vault + amount_in);
    assert_eq!(after.base_vault, before.base_vault - expected_out);
    assert_eq!(after.user_quote, before.user_quote - amount_in);
    assert_eq!(after.user_base, before.user_base + expected_out);
}

#[test]
fn swap_slippage_exceeded() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        22,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 100_000_000;
    let fair_out =
        Calculator::swap_output(amount_in, 0, before.base_vault, before.quote_vault).unwrap();

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Swap {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Swap {
            direction: amm_builders_q2::types::Direction::BaseToQuote,
            amount_in,
            min_amount_out: fair_out.saturating_add(1),
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "ExceededSlippage",
    );
}

#[test]
fn swap_fails_zero_amount_in() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        23,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Swap {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Swap {
            direction: amm_builders_q2::types::Direction::BaseToQuote,
            amount_in: 0,
            min_amount_out: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "AmountTooLow",
    );
}

#[test]
fn swap_fails_when_pool_locked() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        24,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );
    execute_lock(&mut ctx, &user, &pool);

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Swap {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Swap {
            direction: amm_builders_q2::types::Direction::BaseToQuote,
            amount_in: 1,
            min_amount_out: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "PoolLocked",
    );
}

// --- Deposit ---

#[test]
fn deposit_fixed_base_matches_client_preview() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        30,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 200_000_000;
    let (exp_base, exp_quote, exp_lp) = client_deposit_preview(
        amm_builders_q2::types::FixedSide::Base,
        amount_in,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    execute_deposit(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::FixedSide::Base,
        amount_in,
        exp_quote,
        exp_lp,
    );

    let after = read_balances(&ctx, &pool);
    assert_eq!(after.base_vault, before.base_vault + exp_base);
    assert_eq!(after.quote_vault, before.quote_vault + exp_quote);
    assert_eq!(after.user_base, before.user_base - exp_base);
    assert_eq!(after.user_quote, before.user_quote - exp_quote);
    assert_eq!(after.user_lp, before.user_lp + exp_lp);
    assert_eq!(after.lp_supply, before.lp_supply + exp_lp);
}

#[test]
fn deposit_fixed_quote_matches_client_preview() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        31,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 150_000_000;
    let (exp_base, exp_quote, exp_lp) = client_deposit_preview(
        amm_builders_q2::types::FixedSide::Quote,
        amount_in,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    execute_deposit(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::FixedSide::Quote,
        amount_in,
        exp_base,
        exp_lp,
    );

    let after = read_balances(&ctx, &pool);
    assert_eq!(after.base_vault, before.base_vault + exp_base);
    assert_eq!(after.quote_vault, before.quote_vault + exp_quote);
    assert_eq!(after.user_lp, before.user_lp + exp_lp);
}

#[test]
fn deposit_slippage_exceeded_on_max_amount() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        32,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 100_000_000;
    let (_, exp_quote, _) = client_deposit_preview(
        amm_builders_q2::types::FixedSide::Base,
        amount_in,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Deposit {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Deposit {
            fixed_side: amm_builders_q2::types::FixedSide::Base,
            amount_in,
            max_amount: exp_quote.saturating_sub(1),
            min_lp_amount: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "ExceededSlippage",
    );
}

#[test]
fn deposit_slippage_exceeded_on_min_lp() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        33,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let amount_in = 100_000_000;
    let (_, _, exp_lp) = client_deposit_preview(
        amm_builders_q2::types::FixedSide::Base,
        amount_in,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Deposit {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Deposit {
            fixed_side: amm_builders_q2::types::FixedSide::Base,
            amount_in,
            max_amount: u64::MAX,
            min_lp_amount: exp_lp.saturating_add(1),
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "ExceededSlippage",
    );
}

#[test]
fn deposit_fails_zero_amount_in() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        34,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Deposit {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Deposit {
            fixed_side: amm_builders_q2::types::FixedSide::Base,
            amount_in: 0,
            max_amount: u64::MAX,
            min_lp_amount: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "AmountTooLow",
    );
}

#[test]
fn deposit_fails_when_pool_locked() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 3_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        35,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );
    execute_lock(&mut ctx, &user, &pool);

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Deposit {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Deposit {
            fixed_side: amm_builders_q2::types::FixedSide::Base,
            amount_in: 1,
            max_amount: u64::MAX,
            min_lp_amount: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "PoolLocked",
    );
}

// --- Withdraw ---

#[test]
fn withdraw_partial_matches_client_preview() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        40,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let lp_amount = before.user_lp / 4;
    let (exp_base, exp_quote) = client_withdraw_preview(
        lp_amount,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    execute_withdraw(&mut ctx, &user, &pool, lp_amount, exp_base, exp_quote);

    let after = read_balances(&ctx, &pool);
    assert_eq!(after.base_vault, before.base_vault - exp_base);
    assert_eq!(after.quote_vault, before.quote_vault - exp_quote);
    assert_eq!(after.user_base, before.user_base + exp_base);
    assert_eq!(after.user_quote, before.user_quote + exp_quote);
    assert_eq!(after.user_lp, before.user_lp - lp_amount);
    assert_eq!(after.lp_supply, before.lp_supply - lp_amount);
}

#[test]
fn withdraw_full_lp_matches_client_preview() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        41,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let lp_amount = before.user_lp;
    let (exp_base, exp_quote) = client_withdraw_preview(
        lp_amount,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    execute_withdraw(&mut ctx, &user, &pool, lp_amount, exp_base, exp_quote);

    ctx.svm.assert_token_balance(&pool.base_vault, 0);
    ctx.svm.assert_token_balance(&pool.quote_vault, 0);
    ctx.svm.assert_token_balance(&pool.user_lp, 0);
    ctx.svm.assert_mint_supply(&pool.lp_mint, 0);
}

#[test]
fn withdraw_slippage_exceeded() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        42,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let before = read_balances(&ctx, &pool);
    let lp_amount = before.user_lp / 10;
    let (exp_base, exp_quote) = client_withdraw_preview(
        lp_amount,
        before.base_vault,
        before.quote_vault,
        before.lp_supply,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Withdraw {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Withdraw {
            lp_amount,
            min_base_amount: exp_base.saturating_add(1),
            min_quote_amount: exp_quote,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "ExceededSlippage",
    );
}

#[test]
fn withdraw_insufficient_lp() {
    use litesvm_token::Transfer;

    let mut ctx = setup_svm();
    let (user1, base_mint, quote_mint, user1_base, user1_quote) =
        funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user1,
        43,
        base_mint,
        quote_mint,
        user1_base,
        user1_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let user2 = Keypair::new();
    ctx.airdrop(&user2.pubkey(), SOL_AIRDROP).unwrap();
    let user2_lp = CreateAssociatedTokenAccount::new(&mut ctx.svm, &user2, &pool.lp_mint)
        .owner(&user2.pubkey())
        .send()
        .unwrap();

    let lp_to_send = read_balances(&ctx, &pool).user_lp / 4;
    Transfer::new(&mut ctx.svm, &user1, &pool.lp_mint, &user2_lp, lp_to_send)
        .source(&pool.user_lp)
        .send()
        .unwrap();

    let user2_base = CreateAssociatedTokenAccount::new(&mut ctx.svm, &user2, &pool.base_mint)
        .owner(&user2.pubkey())
        .send()
        .unwrap();
    let user2_quote = CreateAssociatedTokenAccount::new(&mut ctx.svm, &user2, &pool.quote_mint)
        .owner(&user2.pubkey())
        .send()
        .unwrap();

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Withdraw {
            payer: user2.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: user2_base,
            user_quote_ata: user2_quote,
            user_lp_ata: user2_lp,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Withdraw {
            lp_amount: lp_to_send.saturating_add(1),
            min_base_amount: 0,
            min_quote_amount: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user2]).unwrap(),
        "InsufficientLpAmount",
    );
}

#[test]
fn withdraw_fails_when_pool_locked() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        44,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );
    execute_lock(&mut ctx, &user, &pool);

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Withdraw {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            lp_mint: pool.lp_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            user_lp_ata: pool.user_lp,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Withdraw {
            lp_amount: 1,
            min_base_amount: 0,
            min_quote_amount: 0,
        })
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "PoolLocked",
    );
}

// --- Lock / unlock ---

#[test]
fn lock_blocks_swap_and_unlock_restores_trading() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        60,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    execute_lock(&mut ctx, &user, &pool);
    let config: amm_builders_q2::accounts::Config = ctx.get_account(&pool.config).unwrap();
    assert!(config.locked);

    let locked_ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Swap {
            payer: user.pubkey(),
            config: pool.config,
            base_mint: pool.base_mint,
            quote_mint: pool.quote_mint,
            base_mint_vault: pool.base_vault,
            quote_mint_vault: pool.quote_vault,
            user_base_ata: pool.user_base,
            user_quote_ata: pool.user_quote,
            token_program: spl_token::ID,
        })
        .args(amm_builders_q2::client::args::Swap {
            direction: amm_builders_q2::types::Direction::BaseToQuote,
            amount_in: 1,
            min_amount_out: 0,
        })
        .instruction()
        .unwrap();
    assert_anchor_err(
        &ctx.execute_instruction(locked_ix, &[&user]).unwrap(),
        "PoolLocked",
    );

    execute_unlock(&mut ctx, &user, &pool);
    let config: amm_builders_q2::accounts::Config = ctx.get_account(&pool.config).unwrap();
    assert!(!config.locked);

    let before = read_balances(&ctx, &pool);
    let swap_out = Calculator::swap_output(50_000_000, pool.fee, before.base_vault, before.quote_vault)
        .unwrap();
    execute_swap(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::Direction::BaseToQuote,
        50_000_000,
        swap_out,
    );
}

#[test]
fn lock_rejects_non_authority() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        61,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let intruder = Keypair::new();
    ctx.airdrop(&intruder.pubkey(), SOL_AIRDROP).unwrap();

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Lock {
            authority: intruder.pubkey(),
            config: pool.config,
        })
        .args(amm_builders_q2::client::args::Lock {})
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&intruder]).unwrap(),
        "Unauthorized",
    );
}

#[test]
fn lock_fails_when_already_locked() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        62,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let lock_ix = || {
        ctx.program()
            .accounts(amm_builders_q2::client::accounts::Lock {
                authority: user.pubkey(),
                config: pool.config,
            })
            .args(amm_builders_q2::client::args::Lock {})
            .instruction()
            .unwrap()
    };

    assert_anchor_err(
        &ctx.execute_instructions(vec![lock_ix(), lock_ix()], &[&user])
            .unwrap(),
        "PoolAlreadyLocked",
    );
}

#[test]
fn unlock_fails_when_pool_not_locked() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 2_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        63,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        1_000_000_000,
        1_000_000_000,
        0,
    );

    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Unlock {
            authority: user.pubkey(),
            config: pool.config,
        })
        .args(amm_builders_q2::client::args::Unlock {})
        .instruction()
        .unwrap();

    assert_anchor_err(
        &ctx.execute_instruction(ix, &[&user]).unwrap(),
        "PoolNotLocked",
    );
}

// --- Integration ---

#[test]
fn end_to_end_initialize_deposit_swap_withdraw() {
    let mut ctx = setup_svm();
    let (user, base_mint, quote_mint, user_base, user_quote) = funded_user(&mut ctx, 5_000_000_000);

    let pool = initialize_pool(
        &mut ctx,
        &user,
        50,
        base_mint,
        quote_mint,
        user_base,
        user_quote,
        2_000_000_000,
        2_000_000_000,
        50,
    );

    let after_init = read_balances(&ctx, &pool);
    let (dep_base, dep_quote, dep_lp) = client_deposit_preview(
        amm_builders_q2::types::FixedSide::Base,
        500_000_000,
        after_init.base_vault,
        after_init.quote_vault,
        after_init.lp_supply,
    );
    execute_deposit(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::FixedSide::Base,
        500_000_000,
        dep_quote,
        dep_lp,
    );

    let after_dep = read_balances(&ctx, &pool);
    assert_eq!(after_dep.base_vault, after_init.base_vault + dep_base);
    assert_eq!(after_dep.quote_vault, after_init.quote_vault + dep_quote);

    let swap_in = 100_000_000;
    let swap_out = Calculator::swap_output(
        swap_in,
        pool.fee,
        after_dep.base_vault,
        after_dep.quote_vault,
    )
    .unwrap();
    execute_swap(
        &mut ctx,
        &user,
        &pool,
        amm_builders_q2::types::Direction::BaseToQuote,
        swap_in,
        swap_out,
    );

    let after_swap = read_balances(&ctx, &pool);
    assert_eq!(after_swap.base_vault, after_dep.base_vault + swap_in);
    assert_eq!(after_swap.quote_vault, after_dep.quote_vault - swap_out);

    let lp_to_burn = after_swap.user_lp;
    let (w_base, w_quote) = client_withdraw_preview(
        lp_to_burn,
        after_swap.base_vault,
        after_swap.quote_vault,
        after_swap.lp_supply,
    );
    execute_withdraw(&mut ctx, &user, &pool, lp_to_burn, w_base, w_quote);

    ctx.svm.assert_token_balance(&pool.base_vault, 0);
    ctx.svm.assert_token_balance(&pool.quote_vault, 0);
    ctx.svm.assert_mint_supply(&pool.lp_mint, 0);
}
