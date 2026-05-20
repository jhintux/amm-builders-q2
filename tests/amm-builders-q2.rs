use anchor_litesvm::{AnchorContext, AnchorLiteSVM, Signer};
use litesvm_token::{CreateAssociatedTokenAccount, CreateMint, MintTo};
use litesvm_utils::{LiteSVM, TestHelpers};
use solana_sdk::{
    pubkey::Pubkey,
    signature::{read_keypair_file, Keypair},
};
use spl_associated_token_account::get_associated_token_address;
use spl_token::native_mint::DECIMALS;

anchor_lang::declare_program!(amm_builders_q2);

fn setup_svm() -> AnchorContext {
    let program_keypair = read_keypair_file("target/deploy/amm_builders_q2-keypair.json")
        .expect("Failed to read program keypair");

    let ctx = AnchorLiteSVM::build_with_program(
        program_keypair.pubkey(),
        include_bytes!("../target/deploy/amm_builders_q2.so"),
    );

    ctx
}

fn create_and_mint(svm: &mut LiteSVM, user: &Keypair, amount: u64) -> (Pubkey, Pubkey) {
    let mint = CreateMint::new(svm, &user)
        .authority(&user.pubkey())
        .decimals(DECIMALS)
        .send()
        .unwrap();

    let ata = CreateAssociatedTokenAccount::new(svm, &user, &mint)
        .owner(&user.pubkey())
        .send()
        .unwrap();

    MintTo::new(svm, user, &mint, &ata, amount).send().unwrap();

    (mint, ata)
}

#[test]
fn initialize() {
    let mut ctx = setup_svm();
    let user = Keypair::new();

    ctx.airdrop(&user.pubkey(), 1_000_000_000).unwrap();

    // mint token A
    let (base_mint, user_base_ata) = create_and_mint(&mut ctx.svm, &user, 1_000_000_000);
    // mint token B
    let (quote_mint, user_quote_ata) = create_and_mint(&mut ctx.svm, &user, 1_000_000_000);

    let seed: u64 = 1;
    let config = ctx
        .svm
        .get_pda(&[b"config", &seed.to_le_bytes()], &ctx.program_id);

    let lp_mint = ctx
        .svm
        .get_pda(&[b"lp_mint", &seed.to_le_bytes()], &ctx.program_id);

    let base_mint_vault = get_associated_token_address(&config, &base_mint);
    let quote_mint_vault = get_associated_token_address(&config, &quote_mint);

    let user_lp_ata = get_associated_token_address(&user.pubkey(), &lp_mint);
    let ix = ctx
        .program()
        .accounts(amm_builders_q2::client::accounts::Initialize {
            payer: user.pubkey(),
            config,
            base_mint,
            quote_mint,
            lp_mint,
            base_mint_vault,
            quote_mint_vault,
            user_base_ata,
            user_quote_ata,
            user_lp_ata,
            associated_token_program: spl_associated_token_account::ID,
            token_program: spl_token::ID,
            system_program: anchor_lang::system_program::ID,
        })
        .args(amm_builders_q2::client::args::Initialize {
            seed,
            init_base_amount: 1_000_000_000,
            init_quote_amount: 1_000_000_000,
            fee: 0,
        })
        .instruction()
        .unwrap();

    ctx.execute_instruction(ix, &[&user])
        .unwrap()
        .assert_success();

    let config: amm_builders_q2::accounts::Config = ctx.get_account(&config).unwrap();
    assert_eq!(config.seed, seed);
    assert_eq!(config.base_mint, base_mint);
    assert_eq!(config.quote_mint, quote_mint);
    assert_eq!(config.lp_mint, lp_mint);
    assert_eq!(config.authority, Some(user.pubkey()));
    assert_eq!(config.locked, false);
    assert_eq!(config.fee, 0);
}
