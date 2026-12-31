#![allow(dead_code)] // The real village funds (phase 6, with food): rules written and tested, not wired yet.
//! One real fund per village; an inhabitant's wealth is a **share** of it. The invariant is checked at each
//! step: the shares (notables + anonymous) add up to the fund's balance. A gap is a visible error, not a drift.

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    /// `balance - shares`: positive = money nobody owns, negative = shares without money.
    Gap(i64),
}

pub fn check(balance: i64, notable_shares: i64, anonymous_share: i64) -> Check {
    match balance - notable_shares - anonymous_share {
        0 => Check::Ok,
        gap => Check::Gap(gap),
    }
}

/// Transfers are a debit then a credit, each with its own idempotency key; a step replayed or interrupted
/// must not double or lose one. The key identifies the transfer, the period and the pair of villages.
pub fn transfer_key(period: i64, from: u128, to: u128) -> String {
    format!("popfund:{period}:{from:032x}:{to:032x}")
}

pub fn debit_key(key: &str) -> String {
    format!("{key}:debit")
}

pub fn credit_key(key: &str) -> String {
    format!("{key}:credit")
}

/// Migration moves the fund of the people who leave, in proportion: `people / population` of the anonymous
/// share (notables carry their own share along, not handled here).
pub fn migrants_share(anonymous_share: i64, population: i64, people: i64) -> i64 {
    if population <= 0 || people <= 0 {
        return 0;
    }
    ((anonymous_share as i128 * people.min(population) as i128) / population as i128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invariant_names_the_gap() {
        assert_eq!(check(100, 30, 70), Check::Ok);
        assert_eq!(check(100, 30, 60), Check::Gap(10));
        assert_eq!(check(100, 50, 70), Check::Gap(-20));
    }

    #[test]
    fn keys_are_stable_and_distinct() {
        let k = transfer_key(7, 1, 2);
        assert_eq!(k, transfer_key(7, 1, 2));
        assert_ne!(k, transfer_key(7, 2, 1));
        assert_ne!(k, transfer_key(8, 1, 2));
        assert_ne!(debit_key(&k), credit_key(&k));
    }

    #[test]
    fn migrants_take_their_proportion_without_overflow() {
        assert_eq!(migrants_share(1000, 100, 10), 100);
        assert_eq!(migrants_share(1000, 100, 500), 1000);
        assert_eq!(migrants_share(1000, 0, 5), 0);
        assert_eq!(migrants_share(i64::MAX, 10, 5), i64::MAX / 2);
    }
}
