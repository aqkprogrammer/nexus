//! Trial and license. Looking is always free, and so is Undo: only removing files needs a
//! license. A paying customer is locked out by Polar's explicit answer and nothing else, so
//! being offline, a server error or a captive portal never counts against them.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{NexusError, Result};
use crate::product::Product;

const KEY: &str = "license_state";
const DAY: i64 = 86_400_000;
pub const TRIAL_DAYS: i64 = 14;
const RECHECK: i64 = 7 * DAY;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct License {
    trial_started: i64,
    /// Latest time ever seen, so winding the clock back does not extend the trial.
    last_seen: i64,
    key: Option<String>,
    activation: Option<String>,
    revoked: bool,
    checked_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "unlocked" (source build), "licensed", "trial", "expired" or "revoked".
    pub state: String,
    pub can_clean: bool,
    pub days_left: i64,
    pub key_hint: Option<String>,
    pub can_buy: bool,
    pub can_manage: bool,
}

pub trait Transport {
    /// Status and body, or an error when no answer arrived at all.
    fn post(&self, path: &str, body: serde_json::Value) -> std::result::Result<(u16, String), String>;
}

pub struct Polar {
    base: String,
}

impl Polar {
    pub fn new(product: &Product) -> Self {
        Self { base: format!("{}/v1/customer-portal/license-keys", product.api.trim_end_matches('/')) }
    }
}

impl Transport for Polar {
    fn post(&self, path: &str, body: serde_json::Value) -> std::result::Result<(u16, String), String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            // A license key must not follow a redirect to another host.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .into();
        let mut answer = agent
            .post(format!("{}/{path}", self.base))
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(|e| e.to_string())?;
        let text = answer.body_mut().with_config().limit(256 * 1024).read_to_string().map_err(|e| e.to_string())?;
        Ok((answer.status().as_u16(), text))
    }
}

fn offline() -> NexusError {
    NexusError::Unavailable("The license server could not be reached. Check your connection and try again.".into())
}

/// Only Polar's own JSON counts as Polar refusing.
fn polar_error(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value["error"].as_str().map(str::to_owned)
}

impl License {
    pub fn load(db: &Db) -> Self {
        db.get_setting(KEY).ok().flatten().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<()> {
        db.set_setting(KEY, &serde_json::to_string(self)?)
    }

    /// Starts the trial on first use and notes the time.
    pub fn touch(&mut self, now: i64) {
        if self.trial_started == 0 {
            self.trial_started = now;
        }
        self.last_seen = self.last_seen.max(now);
    }

    pub fn status(&self, product: &Product, now: i64) -> Status {
        let now = now.max(self.last_seen);
        let left = TRIAL_DAYS - (now - self.trial_started).max(0) / DAY;
        let state = if product.org.is_none() {
            "unlocked"
        } else if self.activation.is_some() && !self.revoked {
            "licensed"
        } else if self.revoked {
            "revoked"
        } else if self.trial_started == 0 || left > 0 {
            "trial"
        } else {
            "expired"
        };
        Status {
            can_clean: matches!(state, "unlocked" | "licensed" | "trial"),
            state: state.to_owned(),
            days_left: left.clamp(0, TRIAL_DAYS),
            key_hint: self.key.as_ref().map(|k| {
                let tail: Vec<char> = k.chars().rev().take(4).collect();
                format!("…{}", tail.into_iter().rev().collect::<String>())
            }),
            can_buy: product.buy_url.is_some(),
            can_manage: product.portal_url.is_some(),
        }
    }

    pub fn activate(&mut self, key: &str, label: &str, product: &Product, http: &dyn Transport, now: i64) -> Result<()> {
        let org = product.org.as_ref().ok_or_else(|| NexusError::Invalid("This build does not need a license.".into()))?;
        let key = key.trim();
        if key.is_empty() || key.len() > 200 {
            return Err(NexusError::Invalid("Enter the license key from your receipt.".into()));
        }
        // Activating the same key again would use up another of the customer's Macs.
        if self.key.as_deref() == Some(key) && self.activation.is_some() && !self.revoked {
            return Ok(());
        }
        let body = serde_json::json!({ "key": key, "organization_id": org, "label": label });
        let (code, text) = http.post("activate", body).map_err(|_| offline())?;
        match (code, polar_error(&text).as_deref()) {
            (200, _) => {
                let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| offline())?;
                let id = value["id"].as_str().ok_or_else(offline)?.to_owned();
                let granted = &value["license_key"];
                let other_product = product.benefit.as_deref().is_some_and(|b| granted["benefit_id"].as_str() != Some(b));
                if other_product || granted["status"].as_str() != Some("granted") {
                    let _ = http.post("deactivate", serde_json::json!({ "key": key, "organization_id": org, "activation_id": id }));
                    return Err(NexusError::License("That key is for a different product.".into()));
                }
                self.key = Some(key.to_owned());
                self.activation = Some(id);
                self.revoked = false;
                self.checked_at = now;
                Ok(())
            }
            (403, Some("NotPermitted")) => Err(NexusError::License(
                "That key cannot be used. It may be active on its maximum number of Macs, or refunded. Deactivate it on another Mac and try again.".into(),
            )),
            (404, Some("ResourceNotFound")) => Err(NexusError::License("That key was not recognised. Check it against your receipt.".into())),
            (422, _) => Err(NexusError::Invalid("That does not look like a license key.".into())),
            _ => Err(offline()),
        }
    }

    pub fn needs_check(&self, now: i64) -> bool {
        self.activation.is_some() && (now - self.checked_at >= RECHECK || now < self.checked_at)
    }

    /// Asks whether the license still stands. Anything but a clear answer changes nothing.
    pub fn recheck(&mut self, product: &Product, http: &dyn Transport, now: i64) {
        let (Some(org), Some(key), Some(activation)) = (&product.org, &self.key, &self.activation) else {
            return;
        };
        let body = serde_json::json!({ "key": key, "organization_id": org, "activation_id": activation, "benefit_id": product.benefit });
        let Ok((code, text)) = http.post("validate", body) else {
            return;
        };
        match (code, polar_error(&text).as_deref()) {
            (200, None) => {
                let granted = serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| v["status"].as_str() == Some("granted"));
                if granted {
                    self.revoked = false;
                    self.checked_at = now;
                }
            }
            (404, Some("ResourceNotFound")) => {
                self.revoked = true;
                self.checked_at = now;
            }
            _ => {}
        }
    }

    /// Frees this Mac's place so the key can be used on another.
    pub fn deactivate(&mut self, product: &Product, http: &dyn Transport) -> Result<()> {
        if let (Some(org), Some(key), Some(activation)) = (&product.org, &self.key, &self.activation) {
            let body = serde_json::json!({ "key": key, "organization_id": org, "activation_id": activation });
            let (code, text) = http.post("deactivate", body).map_err(|_| offline())?;
            let gone = code == 404 && polar_error(&text).as_deref() == Some("ResourceNotFound");
            if code != 204 && !gone {
                return Err(offline());
            }
        }
        self.key = None;
        self.activation = None;
        self.revoked = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    type Answer = std::result::Result<(u16, String), String>;
    struct Fake(RefCell<Vec<Answer>>, RefCell<Vec<String>>);

    impl Transport for Fake {
        fn post(&self, path: &str, _: serde_json::Value) -> Answer {
            self.1.borrow_mut().push(path.into());
            self.0.borrow_mut().remove(0)
        }
    }

    fn fake(answers: &[(u16, &str)]) -> Fake {
        Fake(RefCell::new(answers.iter().map(|(c, b)| Ok((*c, (*b).to_owned()))).collect()), RefCell::default())
    }

    fn product() -> Product {
        Product { org: Some("org".into()), benefit: Some("ben".into()), api: String::new(), buy_url: None, portal_url: None, update_url: None, update_key: None }
    }

    const OK: &str = r#"{"id":"act","license_key":{"status":"granted","benefit_id":"ben"}}"#;
    const GONE: &str = r#"{"error":"ResourceNotFound","detail":"x"}"#;
    const T0: i64 = 1_000 * DAY;

    fn licensed() -> License {
        let mut l = License::default();
        l.touch(T0);
        l.activate("KEY-1234", "Mac", &product(), &fake(&[(200, OK)]), T0).unwrap();
        l
    }

    fn state(l: &License, now: i64) -> String {
        l.status(&product(), now).state
    }

    #[test]
    fn trial_lasts_fourteen_days_then_only_cleaning_stops() {
        let mut l = License::default();
        l.touch(T0);
        assert_eq!(l.status(&product(), T0).days_left, 14);
        assert!(l.status(&product(), T0 + 14 * DAY - 1).can_clean);
        let after = l.status(&product(), T0 + 14 * DAY);
        assert_eq!((after.state.as_str(), after.can_clean, after.days_left), ("expired", false, 0));
    }

    #[test]
    fn winding_the_clock_back_does_not_extend_the_trial() {
        let mut l = License::default();
        l.touch(T0);
        l.touch(T0 + 15 * DAY);
        assert_eq!(state(&l, T0 + DAY), "expired");
        l.touch(T0 - 30 * DAY);
        assert_eq!(state(&l, T0), "expired");
    }

    #[test]
    fn source_builds_are_unlocked_forever() {
        let p = Product { org: None, ..product() };
        let mut l = License::default();
        l.touch(T0);
        assert!(l.status(&p, T0 + 9000 * DAY).can_clean);
        assert!(l.activate("K", "Mac", &p, &fake(&[]), T0).is_err());
    }

    #[test]
    fn a_valid_key_unlocks_and_only_its_tail_is_shown() {
        let s = licensed().status(&product(), T0 + 900 * DAY);
        assert_eq!((s.state.as_str(), s.key_hint.as_deref()), ("licensed", Some("…1234")));
    }

    #[test]
    fn no_answer_or_a_strange_one_never_locks_a_customer() {
        let strange = [(404, "<html>hotel wifi</html>"), (404, "{}"), (403, r#"{"error":"NotPermitted"}"#), (500, ""), (302, ""), (429, ""), (200, "<html>login</html>"), (422, "{}")];
        for answer in strange {
            let mut l = licensed();
            let before = l.clone();
            l.recheck(&product(), &fake(&[answer]), T0 + 400 * DAY);
            assert_eq!(l, before, "{answer:?}");
        }
        let mut l = licensed();
        l.recheck(&product(), &Fake(RefCell::new(vec![Err("offline".into())]), RefCell::default()), T0 + 400 * DAY);
        assert_eq!(state(&l, T0 + 400 * DAY), "licensed");
    }

    #[test]
    fn polars_explicit_refusal_revokes_and_a_later_grant_restores() {
        let mut l = licensed();
        l.recheck(&product(), &fake(&[(404, GONE)]), T0 + 8 * DAY);
        assert_eq!(state(&l, T0 + 8 * DAY), "revoked");
        assert!(!l.status(&product(), T0 + DAY).can_clean);
        l.recheck(&product(), &fake(&[(200, r#"{"status":"granted"}"#)]), T0 + 16 * DAY);
        assert_eq!(state(&l, T0 + 16 * DAY), "licensed");
    }

    #[test]
    fn a_key_for_another_product_is_refused_and_its_place_given_back() {
        let http = fake(&[(200, r#"{"id":"act","license_key":{"status":"granted","benefit_id":"other"}}"#), (204, "")]);
        let mut l = License::default();
        assert!(matches!(l.activate("K", "Mac", &product(), &http, T0), Err(NexusError::License(_))));
        assert_eq!(*http.1.borrow(), ["activate", "deactivate"]);
        assert_eq!(l, License::default());
    }

    #[test]
    fn failed_activation_explains_itself_and_keeps_the_trial() {
        for answer in [(403, r#"{"error":"NotPermitted"}"#), (404, GONE), (404, "<html>"), (500, ""), (200, "{}")] {
            let mut l = License::default();
            l.touch(T0);
            assert!(l.activate("K", "Mac", &product(), &fake(&[answer]), T0).is_err());
            assert_eq!(state(&l, T0), "trial");
        }
    }

    #[test]
    fn reentering_the_same_key_does_not_use_another_mac() {
        let mut l = licensed();
        let http = fake(&[]);
        l.activate(" KEY-1234 ", "Mac", &product(), &http, T0).unwrap();
        assert!(http.1.borrow().is_empty());
    }

    #[test]
    fn deactivating_needs_the_server_so_the_place_is_really_freed() {
        let mut l = licensed();
        assert!(l.deactivate(&product(), &fake(&[(500, "")])).is_err());
        assert_eq!(state(&l, T0), "licensed");
        l.deactivate(&product(), &fake(&[(204, "")])).unwrap();
        assert_eq!(state(&l, T0 + DAY), "trial");
    }

    #[test]
    fn checks_are_weekly() {
        let l = licensed();
        assert!(!l.needs_check(T0 + 6 * DAY));
        assert!(l.needs_check(T0 + 7 * DAY));
        assert!(!License::default().needs_check(T0));
    }

    #[test]
    fn state_survives_a_restart_and_clearing_history() {
        let db = Db::in_memory().unwrap();
        licensed().save(&db).unwrap();
        db.clear_history().unwrap();
        assert_eq!(License::load(&db), licensed());
    }
}
