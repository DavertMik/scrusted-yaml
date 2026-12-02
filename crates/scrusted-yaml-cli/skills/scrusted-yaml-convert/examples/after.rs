// src/billing.rs, after: Rust loads, saves and types; rules/pricing.yml decides.
// Account derives Serialize, and Plan has #[serde(rename_all = "snake_case")]: Plan::Team arrives as "team".
#[derive(Deserialize)]
pub struct Price {
    pub total: Decimal,
}

pub async fn invoice(store: &Store, id: AccountId) -> laravel::Result<Decimal> {
    let account = store.account(id).await?;
    let price: Price = SCRUSTED.resolve_as("pricing.yml", &vars! { account: &account }, &ResolveOptions::default())?;
    store.save_invoice(id, price.total).await?;
    Ok(price.total)
}

// Kept until the old rules are deleted: the file must give what the code gave.
#[cfg(test)]
mod same_as_before {
    use super::*;

    #[test]
    fn pricing_file_matches_the_old_rules() {
        let rules = ScrustedYaml::builder().files(DiskFiles::new("rules/")).build().unwrap();
        let pricing = rules.load("pricing.yml").unwrap();
        for plan in [Plan::Free, Plan::Team, Plan::Business] {
            for seats in [0, 2, 3, 5, 8, 10, 14] {
                for (yearly, nonprofit) in [(false, false), (true, false), (false, true), (true, true)] {
                    let account = Account { plan, seats, yearly, nonprofit };
                    let new: Price = pricing.resolve_as(&vars! { account: &account }, &ResolveOptions::default()).unwrap();
                    assert_eq!(new.total, old_total(&account), "{account:?}");
                }
            }
        }
    }
}
