use anchor_lang::prelude::*;

mod errors;
mod instructions;
mod math;
mod state;

use instructions::*;
use state::FixedSide;

declare_id!("5TUw4ygwTkfZwSjhFonvj8haz4DuQd5vCFhJBHnYmmpc");

#[program]
pub mod amm_builders_q2 {
    use super::*;

    pub fn initialize(
        ctx: Context<Initialize>,
        seed: u64,
        init_base_amount: u64,
        init_quote_amount: u64,
        fee: u16,
    ) -> Result<()> {
        ctx.accounts
            .initialize(seed, init_base_amount, init_quote_amount, fee, &ctx.bumps)
    }

    pub fn deposit(
        ctx: Context<Deposit>,
        fixed_side: FixedSide,
        amount_in: u64,
        max_amount: u64,
        min_lp_amount: u64,
    ) -> Result<()> {
        ctx.accounts
            .deposit(fixed_side, amount_in, max_amount, min_lp_amount)
    }

    /*pub fn withdraw(ctx: Context<Withdraw>) -> Result<()> {
        Ok(())
    }

    pub fn swap(ctx: Context<Swap>) -> Result<()> {
        Ok(())
    }*/
}
