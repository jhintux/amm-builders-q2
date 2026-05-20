use anchor_lang::prelude::*;

mod errors;
mod instructions;
mod math;
mod state;

use instructions::*;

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

    /*pub fn deposit(ctx: Context<Deposit>) -> Result<()> {
        Ok(())
    }

    pub fn withdraw(ctx: Context<Withdraw>) -> Result<()> {
        Ok(())
    }

    pub fn swap(ctx: Context<Swap>) -> Result<()> {
        Ok(())
    }*/
}
