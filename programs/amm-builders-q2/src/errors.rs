use anchor_lang::prelude::*;

#[error_code]
pub enum AmmError {
    #[msg("Conversion failure")]
    ConversionFailure,
    #[msg("Initial LP amount is too less")]
    InitLpAmountTooLess,

    /// instruction exceeds desired slippage limit
    #[msg("instruction exceeds desired slippage limit")]
    ExceededSlippage,
    /// The calculation exchange rate failed.
    #[msg("CalculationExRateFailure")]
    CalculationExRateFailure,
    /// Checked_Sub Overflow
    #[msg("Checked_Sub Overflow")]
    CheckedSubOverflow,
    /// Checked_Add Overflow
    #[msg("Checked_Add Overflow")]
    CheckedAddOverflow,
    /// Checked_Mul Overflow
    #[msg("Checked_Mul Overflow")]
    CheckedMulOverflow,
}