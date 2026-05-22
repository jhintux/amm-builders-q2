use uint::construct_uint;

use crate::errors::AmmError;

construct_uint! {
    pub struct U128(2);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Calculator {}

impl Calculator {
    pub fn to_u128(val: u64) -> Result<u128, AmmError> {
        val.try_into().map_err(|_| AmmError::ConversionFailure)
    }

    pub fn to_u64(val: u128) -> Result<u64, AmmError> {
        val.try_into().map_err(|_| AmmError::ConversionFailure)
    }
    
    pub fn proportional_amount(amount: u64, reserve_in: u64, reserve_out: u64) -> Result<u64, AmmError> {
        Calculator::to_u64(
            U128::from(amount)
                .checked_mul(U128::from(reserve_out))
                .ok_or(AmmError::CheckedMulOverflow)?
                .checked_div(U128::from(reserve_in))
                .ok_or(AmmError::CheckedDivOverflow)?
                .as_u128(),
        )
    }
    
    pub fn liquidity_from_amount(amount: u64, reserve: u64, lp_supply: u64) -> Result<u64, AmmError> {
        Calculator::proportional_amount(amount, reserve, lp_supply)
    }
    
    pub fn amount_from_liquidity(lp_amount: u64, reserve: u64, lp_supply: u64) -> Result<u64, AmmError> {
        Calculator::proportional_amount(lp_amount, lp_supply, reserve)
    }
}