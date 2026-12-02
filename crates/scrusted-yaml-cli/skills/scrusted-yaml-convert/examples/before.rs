// src/billing.rs, before: the pricing rules sit between loading and saving.
pub async fn invoice(store: &Store, id: AccountId) -> laravel::Result<Decimal> {
    let account = store.account(id).await?;

    let (per_seat, included) = match account.plan {
        Plan::Team => (dec!(12), 5),
        Plan::Business => (dec!(20), 10),
        Plan::Free => (dec!(0), 3),
    };
    let paid_seats = account.seats.saturating_sub(included);
    let mut discount = dec!(0);
    if account.yearly {
        discount = dec!(0.25);
    }
    if account.nonprofit {
        discount = discount.max(dec!(0.5));
    }
    let months = if account.yearly { 12 } else { 1 };
    let total = Decimal::from(paid_seats) * per_seat * Decimal::from(months) * (dec!(1) - discount);

    store.save_invoice(id, total).await?;
    Ok(total)
}
