use crate::community_book::LimitOrder;
use crate::engine::{Outcome, Side};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha3::{Digest, Keccak256};

pub type Word = [u8; 32];
pub const ZERO_ADDRESS: &str = "0x0000000000000000000000000000000000000000";
pub fn hash(bytes: impl AsRef<[u8]>) -> Word {
    Keccak256::digest(bytes.as_ref()).into()
}
pub fn hexword(bytes: impl AsRef<[u8]>) -> String {
    format!("0x{}", hex::encode(bytes))
}
pub fn decode<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut out = [0; N];
    hex::decode_to_slice(s.strip_prefix("0x")?, &mut out).ok()?;
    Some(out)
}
pub fn word(value: u64) -> Word {
    let mut out = [0; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}
pub fn address(bytes: [u8; 20]) -> Word {
    let mut result = [0; 32];
    result[12..].copy_from_slice(&bytes);
    result
}
pub fn abi(words: &[Word]) -> Word {
    let mut digest = Keccak256::new();
    for w in words {
        digest.update(w);
    }
    digest.finalize().into()
}
pub fn market_id(market: &str) -> Word {
    hash(format!("lineholt:market:v1:{market}"))
}
pub fn numbers(outcome: Outcome, side: Side) -> (u8, u8) {
    (
        u8::from(outcome == Outcome::No),
        u8::from(side == Side::Sell),
    )
}
pub fn pair(a: Word, b: Word) -> Word {
    if a <= b {
        abi(&[a, b])
    } else {
        abi(&[b, a])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Wallet {
    pub signer: String,
    pub nonce: String,
    pub expiry: u64,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Authorization {
    pub signer: String,
    pub digest: String,
    pub signature: String,
    pub nonce: String,
    pub expiry: u64,
    pub market_id: String,
    pub outcome: u8,
    pub side: u8,
    pub price: i64,
    pub shares: i64,
    pub chain_id: u64,
    pub contract: String,
}

pub struct Intent {
    pub chain: u64,
    pub contract: [u8; 20],
    pub market: Word,
    pub order: LimitOrder,
    pub nonce: Word,
    pub expiry: u64,
}
impl Intent {
    pub fn digest(&self) -> Word {
        let (outcome, side) = numbers(self.order.outcome, self.order.side);
        let domain = abi(&[
            hash("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)"),
            hash("Lineholt"),hash("1"),word(self.chain),address(self.contract)
        ]);
        let order = abi(&[
            hash("Order(bytes32 marketId,uint8 outcome,uint8 side,uint8 price,uint64 shares,uint256 nonce,uint64 expiry)"),
            self.market,word(outcome.into()),word(side.into()),word(self.order.price as u64),
            word(self.order.quantity as u64),self.nonce,word(self.expiry)
        ]);
        hash([&[0x19, 0x01][..], &domain, &order].concat())
    }
    pub fn typed(&self) -> Value {
        let fields = |f: &[(&str, &str)]| {
            f.iter()
                .map(|(name, kind)| json!({"name":name,"type":kind}))
                .collect::<Vec<_>>()
        };
        let (outcome, side) = numbers(self.order.outcome, self.order.side);
        json!({"domain":{"name":"Lineholt","version":"1","chainId":self.chain,"verifyingContract":hexword(self.contract)},
            "primaryType":"Order","types":{
                "EIP712Domain":fields(&[("name","string"),("version","string"),("chainId","uint256"),("verifyingContract","address")]),
                "Order":fields(&[("marketId","bytes32"),("outcome","uint8"),("side","uint8"),("price","uint8"),("shares","uint64"),("nonce","uint256"),("expiry","uint64")])},
            "message":{"marketId":hexword(self.market),"outcome":outcome,"side":side,"price":self.order.price,
                "shares":self.order.quantity,"nonce":hexword(self.nonce),"expiry":self.expiry}})
    }
}
pub fn recover(digest: Word, bytes: [u8; 65]) -> Option<[u8; 20]> {
    use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
    let parity = match bytes[64] {
        0 | 1 => bytes[64],
        27 | 28 => bytes[64] - 27,
        _ => return None,
    };
    let sig = Signature::from_slice(&bytes[..64]).ok()?;
    if sig.normalize_s().is_some() {
        return None;
    }
    let key = VerifyingKey::recover_from_prehash(&digest, &sig, RecoveryId::try_from(parity).ok()?)
        .ok()?;
    hash(&key.to_encoded_point(false).as_bytes()[1..])[12..]
        .try_into()
        .ok()
}
