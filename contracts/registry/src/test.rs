extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, MockAuth, MockAuthInvoke},
    IntoVal,
};

struct Setup {
    env: Env,
    client: RegistryClient<'static>,
    chair: Address,
    manager: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    let client = RegistryClient::new(&env, &env.register(Registry, ()));
    let chair = Address::generate(&env);
    let manager = Address::generate(&env);
    Setup {
        env,
        client,
        chair,
        manager,
    }
}

impl Setup {
    fn text(&self, s: &str) -> String {
        String::from_str(&self.env, s)
    }
    fn estate(&self) -> u64 {
        self.client
            .create_estate(&self.chair, &self.manager, &self.text("Palm Court"))
    }
}

#[test]
fn creates_estates_with_increasing_ids() {
    let s = setup();
    assert_eq!(s.client.estate_count(), 0);
    assert_eq!(s.estate(), 1);
    assert_eq!(s.estate(), 2);
    assert_eq!(s.client.estate_count(), 2);
    let e = s.client.estate(&1);
    assert_eq!(e.chair, s.chair);
    assert_eq!(e.manager, s.manager);
    assert!(!e.sealed);
}

#[test]
fn chair_and_manager_must_differ() {
    let s = setup();
    assert_eq!(
        s.client
            .try_create_estate(&s.chair, &s.chair, &s.text("Palm Court")),
        Err(Ok(Error::ChairIsManager))
    );
    let id = s.estate();
    assert_eq!(
        s.client.try_set_manager(&id, &s.chair),
        Err(Ok(Error::ChairIsManager))
    );
}

#[test]
fn rejects_empty_and_oversized_text() {
    let s = setup();
    assert_eq!(
        s.client
            .try_create_estate(&s.chair, &s.manager, &s.text("")),
        Err(Ok(Error::InvalidText))
    );
    let id = s.estate();
    let long = "x".repeat(MAX_TEXT_LEN as usize + 1);
    assert_eq!(
        s.client.try_add_unit(&id, &s.text(&long), &s.chair),
        Err(Ok(Error::InvalidText))
    );
}

#[test]
fn sealing_freezes_the_unit_list() {
    let s = setup();
    let id = s.estate();
    assert_eq!(s.client.try_seal_units(&id), Err(Ok(Error::NoUnits)));
    let owner = Address::generate(&s.env);
    assert_eq!(s.client.add_unit(&id, &s.text("A1"), &owner), 1);
    s.client.seal_units(&id);
    assert_eq!(
        s.client.try_add_unit(&id, &s.text("A2"), &owner),
        Err(Ok(Error::EstateSealed))
    );
    assert_eq!(s.client.try_seal_units(&id), Err(Ok(Error::EstateSealed)));
    assert_eq!(s.client.estate(&id).unit_count, 1);
}

#[test]
fn owner_transfers_unit_after_sealing() {
    let s = setup();
    let id = s.estate();
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    let unit = s.client.add_unit(&id, &s.text("A1"), &a);
    s.client.seal_units(&id);
    s.client.transfer_unit(&id, &unit, &b);
    assert_eq!(s.client.unit(&id, &unit).owner, b);
}

#[test]
fn chair_cannot_transfer_someone_elses_unit() {
    let s = setup();
    let id = s.estate();
    let owner = Address::generate(&s.env);
    let unit = s.client.add_unit(&id, &s.text("A1"), &owner);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &s.chair,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "transfer_unit",
                args: (id, unit, s.chair.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_transfer_unit(&id, &unit, &s.chair);
    assert!(result.is_err());
    assert_eq!(s.client.unit(&id, &unit).owner, owner);
}

#[test]
fn manager_cannot_appoint_a_successor() {
    let s = setup();
    let id = s.estate();
    let next = Address::generate(&s.env);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &s.manager,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "set_manager",
                args: (id, next.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_set_manager(&id, &next);
    assert!(result.is_err());
    s.env.mock_all_auths();
    s.client.set_manager(&id, &next);
    assert_eq!(s.client.estate(&id).manager, next);
}

#[test]
fn unknown_ids_are_reported() {
    let s = setup();
    assert_eq!(s.client.try_estate(&9), Err(Ok(Error::EstateNotFound)));
    let id = s.estate();
    assert_eq!(s.client.try_unit(&id, &1), Err(Ok(Error::UnitNotFound)));
}

/// A sealed estate with one generated owner per unit.
fn sealed(s: &Setup, units: u32) -> (u64, std::vec::Vec<Address>) {
    let id = s.estate();
    let owners: std::vec::Vec<Address> = (0..units).map(|_| Address::generate(&s.env)).collect();
    for owner in &owners {
        s.client.add_unit(&id, &s.text("unit"), owner);
    }
    s.client.seal_units(&id);
    (id, owners)
}

#[test]
fn a_majority_replaces_the_chair_without_the_old_one() {
    let s = setup();
    let (id, owners) = sealed(&s, 3);
    let next = Address::generate(&s.env);
    for unit in [1_u32, 2] {
        assert_eq!(s.client.estate(&id).chair, s.chair);
        s.client
            .mock_auths(&[MockAuth {
                address: &owners[unit as usize - 1],
                invoke: &MockAuthInvoke {
                    contract: &s.client.address,
                    fn_name: "vote_chair",
                    args: (id, unit, next.clone()).into_val(&s.env),
                    sub_invokes: &[],
                },
            }])
            .vote_chair(&id, &unit, &next);
    }
    assert_eq!(s.client.estate(&id).chair, next);
    // The term is over, so old ballots are gone.
    assert_eq!(s.client.chair_vote_of(&id, &1), None);
}

#[test]
fn half_the_units_cannot_replace_the_chair() {
    let s = setup();
    let (id, _) = sealed(&s, 4);
    let next = Address::generate(&s.env);
    s.client.vote_chair(&id, &1, &next);
    s.client.vote_chair(&id, &2, &next);
    // Voting again for the same person must not count twice.
    s.client.vote_chair(&id, &2, &next);
    assert_eq!(s.client.estate(&id).chair, s.chair);
}

#[test]
fn switching_moves_the_vote() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &a);
    s.client.vote_chair(&id, &1, &b);
    assert_eq!(s.client.chair_vote_of(&id, &1), Some(b.clone()));
    s.client.vote_chair(&id, &2, &a);
    assert_eq!(s.client.estate(&id).chair, s.chair);
    s.client.vote_chair(&id, &3, &b);
    assert_eq!(s.client.estate(&id).chair, b);
}

#[test]
fn a_sold_unit_still_has_one_chair_vote() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let next = Address::generate(&s.env);
    s.client.vote_chair(&id, &1, &next);
    s.client.transfer_unit(&id, &1, &Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &next);
    assert_eq!(s.client.estate(&id).chair, s.chair);
}

#[test]
fn old_ballots_do_not_carry_into_the_next_term() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &b);
    s.client.vote_chair(&id, &2, &a);
    s.client.vote_chair(&id, &3, &a);
    assert_eq!(s.client.estate(&id).chair, a);
    s.client.vote_chair(&id, &2, &b);
    assert_eq!(s.client.estate(&id).chair, a);
}

#[test]
fn chair_votes_are_refused_when_they_make_no_sense() {
    let s = setup();
    let open = s.estate();
    let owner = Address::generate(&s.env);
    s.client.add_unit(&open, &s.text("A1"), &owner);
    assert_eq!(
        s.client.try_vote_chair(&open, &1, &owner),
        Err(Ok(Error::EstateNotSealed))
    );
    let (id, _) = sealed(&s, 1);
    assert_eq!(
        s.client.try_vote_chair(&id, &1, &s.manager),
        Err(Ok(Error::ChairIsManager))
    );
    assert_eq!(
        s.client.try_vote_chair(&id, &1, &s.chair),
        Err(Ok(Error::AlreadyChair))
    );
    let outsider = Address::generate(&s.env);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &outsider,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "vote_chair",
                args: (id, 1_u32, outsider.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_vote_chair(&id, &1, &outsider);
    assert!(result.is_err());
}
