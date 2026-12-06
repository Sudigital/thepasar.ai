//! Thepasar on-chain state.
//!
//! The program stores the decision record and the paper position. The agent
//! signs `record_decision`; anyone can read the record and recompute the
//! evidence hash off-chain to prove the call was made before the move.

// Anchor's `#[program]`/`declare_id!` expansions trip this lint on the host.
#![allow(clippy::diverging_sub_expression)]

use anchor_lang::prelude::*;

declare_id!("EPtn4zYW9rHuWspbnoE3pPFeLADL1V3YNmD23nBU8DyM");

/// Action codes shared with the client (`crates/chain`).
const ACTION_BUY: u8 = 0;

const DESK_SPACE: usize = 8 + 32 + 4 + 64 + 1;
const RECORD_SPACE: usize = 8 + 32 + 8 + 1 + 8 + 32 + 32 + 8;
const POSITION_SPACE: usize = 8 + 32 + 32 + 8 + 8 + 8 + 1 + 8 + 32 + 8 + 1 + 8;

#[program]
pub mod thepasar {
    use super::*;

    pub fn init_desk(ctx: Context<InitDesk>, name: String) -> Result<()> {
        let desk = &mut ctx.accounts.desk;
        desk.authority = ctx.accounts.authority.key();
        desk.name = name;
        desk.bump = ctx.bumps.desk;
        Ok(())
    }

    pub fn record_decision(
        ctx: Context<RecordDecision>,
        nonce: u64,
        action: u8,
        size_usd: u64,
        evidence_hash: [u8; 32],
        decision_hash: [u8; 32],
    ) -> Result<()> {
        let record = &mut ctx.accounts.record;
        record.desk = ctx.accounts.desk.key();
        record.nonce = nonce;
        record.action = action;
        record.size_usd = size_usd;
        record.evidence_hash = evidence_hash;
        record.decision_hash = decision_hash;
        record.created_at = Clock::get()?.unix_timestamp;
        Ok(())
    }

    pub fn open_position(
        ctx: Context<OpenPosition>,
        nonce: u64,
        size_usd: u64,
        entry_price: u64,
    ) -> Result<()> {
        let record = &ctx.accounts.decision_record;
        require!(record.action == ACTION_BUY, DeskError::NotABuyDecision);
        let position = &mut ctx.accounts.position;
        position.desk = ctx.accounts.desk.key();
        position.token = ctx.accounts.token.key();
        position.nonce = nonce;
        position.size_usd = size_usd;
        position.entry_price = entry_price;
        position.exit_price = None;
        position.evidence_hash = record.evidence_hash;
        position.opened_at = Clock::get()?.unix_timestamp;
        position.closed_at = None;
        Ok(())
    }

    pub fn close_position(ctx: Context<ClosePosition>, exit_price: u64) -> Result<()> {
        let position = &mut ctx.accounts.position;
        require!(position.closed_at.is_none(), DeskError::AlreadyClosed);
        position.exit_price = Some(exit_price);
        position.closed_at = Some(Clock::get()?.unix_timestamp);
        Ok(())
    }
}

#[account]
pub struct DeskConfig {
    pub authority: Pubkey,
    pub name: String,
    pub bump: u8,
}

#[account]
pub struct DecisionRecord {
    pub desk: Pubkey,
    pub nonce: u64,
    pub action: u8,
    pub size_usd: u64,
    pub evidence_hash: [u8; 32],
    pub decision_hash: [u8; 32],
    pub created_at: i64,
}

#[account]
pub struct Position {
    pub desk: Pubkey,
    pub token: Pubkey,
    pub nonce: u64,
    pub size_usd: u64,
    pub entry_price: u64,
    pub exit_price: Option<u64>,
    pub evidence_hash: [u8; 32],
    pub opened_at: i64,
    pub closed_at: Option<i64>,
}

#[derive(Accounts)]
pub struct InitDesk<'info> {
    #[account(
        init,
        payer = authority,
        space = DESK_SPACE,
        seeds = [b"desk", authority.key().as_ref()],
        bump
    )]
    pub desk: Account<'info, DeskConfig>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(nonce: u64)]
pub struct RecordDecision<'info> {
    #[account(seeds = [b"desk", authority.key().as_ref()], bump = desk.bump)]
    pub desk: Account<'info, DeskConfig>,
    #[account(
        init,
        payer = authority,
        space = RECORD_SPACE,
        seeds = [b"decision", desk.key().as_ref(), &nonce.to_le_bytes()],
        bump
    )]
    pub record: Account<'info, DecisionRecord>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(nonce: u64)]
pub struct OpenPosition<'info> {
    #[account(seeds = [b"desk", authority.key().as_ref()], bump = desk.bump)]
    pub desk: Account<'info, DeskConfig>,
    /// The record this position is grounded in: same desk, same nonce.
    #[account(
        seeds = [b"decision", desk.key().as_ref(), &nonce.to_le_bytes()],
        bump,
        has_one = desk,
    )]
    pub decision_record: Account<'info, DecisionRecord>,
    /// CHECK: any token mint; the position only stores its key.
    pub token: UncheckedAccount<'info>,
    #[account(
        init,
        payer = authority,
        space = POSITION_SPACE,
        seeds = [b"position", desk.key().as_ref(), token.key().as_ref(), &nonce.to_le_bytes()],
        bump
    )]
    pub position: Account<'info, Position>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ClosePosition<'info> {
    #[account(seeds = [b"desk", authority.key().as_ref()], bump = desk.bump)]
    pub desk: Account<'info, DeskConfig>,
    #[account(mut, has_one = desk)]
    pub position: Account<'info, Position>,
    pub authority: Signer<'info>,
}

#[error_code]
pub enum DeskError {
    #[msg("position is already closed")]
    AlreadyClosed,
    #[msg("a position needs a BUY decision record")]
    NotABuyDecision,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> Pubkey {
        Pubkey::new_from_array([byte; 32])
    }

    #[test]
    fn desk_space_covers_the_borsh_payload() {
        let desk = DeskConfig {
            authority: key(7),
            name: "x".repeat(64),
            bump: 255,
        };
        assert_eq!(8 + borsh::to_vec(&desk).unwrap().len(), DESK_SPACE);
    }

    #[test]
    fn record_space_covers_the_borsh_payload() {
        let record = DecisionRecord {
            desk: key(1),
            nonce: u64::MAX,
            action: ACTION_BUY,
            size_usd: u64::MAX,
            evidence_hash: [9u8; 32],
            decision_hash: [8u8; 32],
            created_at: i64::MIN,
        };
        assert_eq!(8 + borsh::to_vec(&record).unwrap().len(), RECORD_SPACE);
    }

    #[test]
    fn position_space_covers_the_borsh_payload() {
        let position = Position {
            desk: key(1),
            token: key(2),
            nonce: u64::MAX,
            size_usd: u64::MAX,
            entry_price: u64::MAX,
            exit_price: Some(u64::MAX),
            evidence_hash: [9u8; 32],
            opened_at: i64::MIN,
            closed_at: Some(i64::MAX),
        };
        assert_eq!(8 + borsh::to_vec(&position).unwrap().len(), POSITION_SPACE);
    }

    #[test]
    fn action_codes_match_the_client_contract() {
        assert_eq!(ACTION_BUY, 0);
    }
}
