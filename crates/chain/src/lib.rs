//! Devnet recorder for the `thepasar` Anchor program.
//!
//! The API signs `record_decision` with the desk authority keypair, so the
//! decision log lives on-chain and not only in Postgres. Instruction data is
//! built by hand (Anchor's discriminator plus Borsh arguments) so the client
//! does not need a generated IDL, which this toolchain cannot produce.

use anyhow::{anyhow, Context, Result};
use policy::{Action, Decision};
use sha2::{Digest, Sha256};
use solana_commitment_config::CommitmentConfig;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signature};
use solana_sdk::signer::Signer;
use solana_sdk::transaction::Transaction;
use std::path::Path;

/// The system program: 32 zero bytes.
const SYSTEM_PROGRAM: Pubkey = Pubkey::new_from_array([0u8; 32]);

/// `sha256("global:record_decision")[..8]`, pinned by a test.
pub const RECORD_DISCRIMINATOR: [u8; 8] = [0x0d, 0x99, 0x96, 0xe9, 0x13, 0xc6, 0x66, 0x8c];
/// `sha256("global:init_desk")[..8]`, pinned by a test.
pub const INIT_DESK_DISCRIMINATOR: [u8; 8] = [0xd7, 0xb5, 0x5f, 0xf5, 0x1f, 0xbe, 0x40, 0xd0];

/// On-chain action codes. The program stores a `u8`; these are its contract.
pub const ACTION_BUY: u8 = 0;
pub const ACTION_WATCH: u8 = 1;
pub const ACTION_AVOID: u8 = 2;
pub const ACTION_EXIT: u8 = 3;

pub fn action_code(action: Action) -> u8 {
    match action {
        Action::Buy => ACTION_BUY,
        Action::Watch => ACTION_WATCH,
        Action::Avoid => ACTION_AVOID,
        Action::Exit => ACTION_EXIT,
    }
}

fn anchor_discriminator(name: &str) -> [u8; 8] {
    let digest = Sha256::digest(format!("global:{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}

/// The desk PDA owned by `authority`.
pub fn desk_address(program: &Pubkey, authority: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"desk", authority.as_ref()], program)
}

/// The decision record PDA for one desk and nonce.
pub fn record_address(program: &Pubkey, desk: &Pubkey, nonce: u64) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"decision", desk.as_ref(), &nonce.to_le_bytes()], program)
}

/// Decode the 64-char hex evidence hash into the 32 bytes the program stores.
pub fn hash_bytes(hex_hash: &str) -> Result<[u8; 32]> {
    let raw = hex::decode(hex_hash).context("evidence hash is not hex")?;
    raw.try_into().map_err(|_| {
        anyhow!(
            "evidence hash must be 32 bytes, got {} bytes",
            hex_hash.len() / 2
        )
    })
}

/// SHA-256 over the canonical decision JSON, the second hash in the record.
pub fn decision_hash(decision: &Decision) -> [u8; 32] {
    let json = serde_json::to_vec(decision).expect("decision is always serializable");
    Sha256::digest(&json).into()
}

/// `init_desk(name)`: desk PDA, payer/authority, system program.
pub fn init_desk_instruction(program: &Pubkey, authority: &Pubkey, name: &str) -> Instruction {
    let (desk, _) = desk_address(program, authority);
    let mut data = Vec::with_capacity(8 + 4 + name.len());
    data.extend_from_slice(&anchor_discriminator("init_desk"));
    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
    data.extend_from_slice(name.as_bytes());
    Instruction {
        program_id: *program,
        accounts: vec![
            AccountMeta::new(desk, false),
            AccountMeta::new(*authority, true),
            AccountMeta::new_readonly(SYSTEM_PROGRAM, false),
        ],
        data,
    }
}

/// `record_decision(nonce, action, size_usd, evidence_hash, decision_hash)`.
///
/// `size_usd` is whole US dollars; the program stores `u64`.
pub fn record_instruction(
    program: &Pubkey,
    authority: &Pubkey,
    nonce: u64,
    decision: &Decision,
) -> Result<Instruction> {
    let (desk, _) = desk_address(program, authority);
    let (record, _) = record_address(program, &desk, nonce);
    let evidence = hash_bytes(&decision.evidence_hash)?;
    let decision_hash = decision_hash(decision);
    let size_usd = decision.size_usd.round();
    if !(0.0..=u64::MAX as f64).contains(&size_usd) {
        return Err(anyhow!(
            "decision size {size_usd} does not fit the program's u64"
        ));
    }
    let mut data = Vec::with_capacity(8 + 8 + 1 + 8 + 32 + 32);
    data.extend_from_slice(&anchor_discriminator("record_decision"));
    data.extend_from_slice(&nonce.to_le_bytes());
    data.push(action_code(decision.action));
    data.extend_from_slice(&(size_usd as u64).to_le_bytes());
    data.extend_from_slice(&evidence);
    data.extend_from_slice(&decision_hash);
    Ok(Instruction {
        program_id: *program,
        accounts: vec![
            AccountMeta::new_readonly(desk, false),
            AccountMeta::new(record, false),
            AccountMeta::new(*authority, true),
            AccountMeta::new_readonly(SYSTEM_PROGRAM, false),
        ],
        data,
    })
}

/// A unique-enough seed for one record; millisecond time is monotonic per API
/// instance and collisions across instances only fail the PDA init.
pub fn nonce_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Everything needed to sign a record: RPC, payer, program.
pub struct Chain {
    rpc: solana_client::nonblocking::rpc_client::RpcClient,
    authority: Keypair,
    program_id: Pubkey,
}

impl Chain {
    pub fn connect(rpc_url: impl Into<String>, program_id: &str, keypair: &Path) -> Result<Self> {
        let program_id: Pubkey = program_id
            .parse()
            .with_context(|| format!("THEPASAR_PROGRAM_ID {program_id:?} is not a pubkey"))?;
        let authority = read_keypair_file(keypair)
            .map_err(|e| anyhow!("cannot read the desk keypair at {}: {e}", keypair.display()))?;
        Ok(Self {
            rpc: solana_client::nonblocking::rpc_client::RpcClient::new(rpc_url.into()),
            authority,
            program_id,
        })
    }

    pub fn authority(&self) -> Pubkey {
        self.authority.pubkey()
    }

    pub fn program_id(&self) -> Pubkey {
        self.program_id
    }

    async fn send(&self, instructions: &[Instruction]) -> Result<Signature> {
        let blockhash = self
            .rpc
            .get_latest_blockhash()
            .await
            .context("cannot fetch a recent blockhash")?;
        let tx = Transaction::new_signed_with_payer(
            instructions,
            Some(&self.authority.pubkey()),
            &[&self.authority],
            blockhash,
        );
        self.rpc
            .send_and_confirm_transaction(&tx)
            .await
            .context("devnet rejected the transaction")
    }

    async fn desk_exists(&self, desk: &Pubkey) -> Result<bool> {
        Ok(self
            .rpc
            .get_account_with_commitment(desk, CommitmentConfig::confirmed())
            .await?
            .value
            .is_some())
    }

    /// Create the desk PDA when it is missing. Idempotent and safe to race:
    /// the second creator fails and the caller retries the record instead.
    async fn ensure_desk(&self) -> Result<()> {
        let (desk, _) = desk_address(&self.program_id, &self.authority.pubkey());
        if self.desk_exists(&desk).await? {
            return Ok(());
        }
        let ix = init_desk_instruction(&self.program_id, &self.authority.pubkey(), "thepasar");
        match self.send(&[ix]).await {
            Ok(sig) => {
                tracing::info!(%desk, %sig, "initialized the on-chain desk");
                Ok(())
            }
            // Another instance initialized it between the check and the send.
            Err(e) => {
                if self.desk_exists(&desk).await? {
                    Ok(())
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Sign and confirm `record_decision`; returns the transaction signature.
    pub async fn record(&self, decision: &Decision, nonce: u64) -> Result<String> {
        self.ensure_desk().await?;
        let ix = record_instruction(&self.program_id, &self.authority.pubkey(), nonce, decision)?;
        let sig = self.send(&[ix]).await?;
        Ok(sig.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision() -> Decision {
        Decision {
            token: "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263".into(),
            action: Action::Buy,
            size_usd: 200.0,
            confidence: 0.72,
            reasons: vec!["clears every block".into()],
            evidence_hash: "a".repeat(64),
        }
    }

    fn program() -> Pubkey {
        "EPtn4zYW9rHuWspbnoE3pPFeLADL1V3YNmD23nBU8DyM"
            .parse()
            .unwrap()
    }

    fn authority() -> Pubkey {
        "2VNKqH3aL3xQkZGZ7wj3F6GWZ5E6VSovs3svLesaxwCo"
            .parse()
            .unwrap()
    }

    #[test]
    fn discriminators_match_anchor() {
        assert_eq!(
            anchor_discriminator("record_decision"),
            RECORD_DISCRIMINATOR
        );
        assert_eq!(anchor_discriminator("init_desk"), INIT_DESK_DISCRIMINATOR);
        assert_ne!(RECORD_DISCRIMINATOR, INIT_DESK_DISCRIMINATOR);
    }

    #[test]
    fn record_data_matches_the_program_layout() {
        let ix = record_instruction(&program(), &authority(), 7, &decision()).unwrap();
        assert_eq!(ix.data.len(), 8 + 8 + 1 + 8 + 32 + 32);
        assert_eq!(&ix.data[..8], &RECORD_DISCRIMINATOR);
        assert_eq!(&ix.data[8..16], &7u64.to_le_bytes());
        assert_eq!(ix.data[16], ACTION_BUY);
        assert_eq!(&ix.data[17..25], &200u64.to_le_bytes());
        assert_eq!(&ix.data[25..57], &[0xaa; 32]);
    }

    #[test]
    fn record_accounts_are_desk_record_authority_system() {
        let ix = record_instruction(&program(), &authority(), 7, &decision()).unwrap();
        let (desk, _) = desk_address(&program(), &authority());
        let (record, _) = record_address(&program(), &desk, 7);
        assert_eq!(ix.program_id, program());
        assert_eq!(ix.accounts.len(), 4);
        assert_eq!(ix.accounts[0].pubkey, desk);
        assert!(!ix.accounts[0].is_writable && !ix.accounts[0].is_signer);
        assert_eq!(ix.accounts[1].pubkey, record);
        assert!(ix.accounts[1].is_writable && !ix.accounts[1].is_signer);
        assert_eq!(ix.accounts[2].pubkey, authority());
        assert!(ix.accounts[2].is_writable && ix.accounts[2].is_signer);
        assert_eq!(ix.accounts[3].pubkey, SYSTEM_PROGRAM);
    }

    #[test]
    fn record_pda_changes_with_the_nonce() {
        let (desk, _) = desk_address(&program(), &authority());
        assert_ne!(
            record_address(&program(), &desk, 1).0,
            record_address(&program(), &desk, 2).0
        );
    }

    #[test]
    fn init_desk_data_carries_the_name() {
        let ix = init_desk_instruction(&program(), &authority(), "thepasar");
        assert_eq!(&ix.data[..8], &INIT_DESK_DISCRIMINATOR);
        assert_eq!(&ix.data[8..12], &8u32.to_le_bytes());
        assert_eq!(&ix.data[12..], b"thepasar");
        assert_eq!(ix.accounts.len(), 3);
        assert_eq!(
            ix.accounts[0].pubkey,
            desk_address(&program(), &authority()).0
        );
        assert!(ix.accounts[1].is_signer);
    }

    #[test]
    fn hash_bytes_accepts_64_hex_and_rejects_the_rest() {
        assert_eq!(hash_bytes(&"0f".repeat(32)).unwrap(), [0x0f; 32]);
        assert!(hash_bytes("00").is_err());
        assert!(hash_bytes(&"zz".repeat(32)).is_err());
    }

    #[test]
    fn decision_hash_is_stable_and_field_sensitive() {
        assert_eq!(decision_hash(&decision()), decision_hash(&decision()));
        let mut other = decision();
        other.size_usd = 201.0;
        assert_ne!(decision_hash(&decision()), decision_hash(&other));
    }

    #[test]
    fn nonce_is_a_recent_millisecond_timestamp() {
        assert!(nonce_now() > 1_700_000_000_000);
    }

    #[test]
    fn every_action_has_a_distinct_code() {
        let codes = [
            action_code(Action::Buy),
            action_code(Action::Watch),
            action_code(Action::Avoid),
            action_code(Action::Exit),
        ];
        assert_eq!(codes, [0, 1, 2, 3]);
    }

    #[test]
    fn a_size_too_large_for_u64_is_rejected() {
        let mut d = decision();
        d.size_usd = 1e300;
        assert!(record_instruction(&program(), &authority(), 1, &d).is_err());
    }

    /// Real devnet round trip. Run with:
    /// `THEPASAR_PROGRAM_ID=$ID THEPASAR_KEYPAIR=$HOME/.config/solana/sudigital-dev.json \
    ///  cargo test -p chain -- --ignored`
    #[tokio::test]
    #[ignore = "signs a real devnet transaction"]
    async fn records_a_decision_on_devnet() {
        let program = std::env::var("THEPASAR_PROGRAM_ID").expect("THEPASAR_PROGRAM_ID");
        let keypair = std::env::var("THEPASAR_KEYPAIR").expect("THEPASAR_KEYPAIR");
        let rpc = std::env::var("SOLANA_RPC_URL")
            .unwrap_or_else(|_| "https://api.devnet.solana.com".into());
        let chain = Chain::connect(rpc, &program, Path::new(&keypair)).unwrap();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let sig = chain.record(&decision(), nonce).await.unwrap();
        eprintln!("recorded decision {nonce}: {sig}");

        // Read the account back: a landing transaction is not proof the record
        // holds what the policy decided.
        let (desk, _) = desk_address(&chain.program_id(), &chain.authority());
        let (record, _) = record_address(&chain.program_id(), &desk, nonce);
        let account = chain
            .rpc
            .get_account(&record)
            .await
            .expect("record account");
        let data = account.data;
        let discriminator = Sha256::digest(b"account:DecisionRecord");
        assert_eq!(&data[..8], &discriminator[..8]);
        assert_eq!(u64::from_le_bytes(data[40..48].try_into().unwrap()), nonce);
        assert_eq!(data[48], ACTION_BUY);
        assert_eq!(u64::from_le_bytes(data[49..57].try_into().unwrap()), 200);
        assert_eq!(&data[57..89], &[0xaa; 32]);
    }
}
