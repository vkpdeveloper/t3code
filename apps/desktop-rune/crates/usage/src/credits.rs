//! Using a banked reset, which spends it for good and so asks first.

use rune::Tx;
use serde_json::Value;
use t3_core::{App, RpcError};
use t3_prefs::t;
use t3_ui::{Confirm, confirm};

use crate::limits::Redeem;
use crate::notices::CreditChoice;
use crate::state::{Redemption, Usage};

pub fn ask(app: &mut App, tx: &mut Tx, account: String, redeem: Redeem, choice: CreditChoice) {
    let question = Confirm::new(t!(app, "Use a reset credit?"))
        .body(choice.confirm)
        .cancel_label(t!(app, "Cancel"))
        .action(t!(app, "Use credit"))
        .on_confirm(move |app, tx| spend(app, tx, &account, &redeem, choice.credit.as_deref()));
    confirm(app, tx, question);
}

fn spend(app: &mut App, tx: &mut Tx, account: &str, redeem: &Redeem, credit: Option<&str>) {
    let redeems = &mut app.get_mut::<Usage>().redeems;
    if redeems.get(account) == Some(&Redemption::Using) {
        return;
    }
    redeems.insert(account.to_owned(), Redemption::Using);
    let account = account.to_owned();
    let (to, payload) = (redeem.environment(), redeem.payload(credit));
    app.call(to, "provider.consumeResetCredit", payload, move |app, tx, result| {
        let done = Redemption::Done(said(app, result));
        app.get_mut::<Usage>().redeems.insert(account, done);
        tx.animated();
    });
    tx.animated();
}

fn said(app: &App, result: Result<Value, RpcError>) -> String {
    let reply = match result {
        Ok(reply) => reply,
        Err(why) => {
            let why = why.to_string();
            let failed = t!(app, "Could not use the reset credit.");
            return if why.is_empty() { failed } else { why };
        }
    };
    if let Some(warning) = reply["warning"].as_str() {
        return warning.to_owned();
    }
    match reply["outcome"].as_str() {
        Some("reset") => t!(app, "Reset applied. Your windows have cleared."),
        Some("nothingToReset") => t!(app, "Nothing to reset right now."),
        Some("noCredit") => t!(app, "No reset credit left."),
        Some("alreadyRedeemed") => t!(app, "That credit was already redeemed."),
        _ => t!(app, "Could not use the reset credit."),
    }
}
