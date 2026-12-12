//! Notification policy for the new-application alert and the impersonation anomaly.

use std::cell::Cell;
use std::rc::Rc;

use anyhow::Result;
use kernelpulse_collector::notify::{Notifications, Notifier};
use kernelpulse_core::analyzer::{Anomaly, Severity};
use kernelpulse_core::identity::Signature;
use kernelpulse_core::lang::Lang;

struct Counting(Rc<Cell<usize>>);

impl Notifier for Counting {
    fn send(&self, _title: &str, _body: &str) -> Result<()> {
        self.0.set(self.0.get() + 1);
        Ok(())
    }
}

#[test]
fn new_application_sends_no_notification() {
    let calls = Rc::new(Cell::new(0));
    let mut n = Notifications::new(Box::new(Counting(calls.clone())));
    let packaged = Signature::Packaged {
        manager: "dpkg".into(),
    };
    let info = Anomaly::new_application(7, "gamma", &packaged, 1.0);
    let warning = Anomaly::new_application(8, "delta", &Signature::Unsigned, 1.0);
    assert_eq!(info.severity, Severity::Info);
    assert_eq!(warning.severity, Severity::Warning);
    n.on_anomalies(&[info, warning], 1.0, true, Lang::En);
    assert_eq!(calls.get(), 0);

    let impersonation = Anomaly::impersonation(9, "svchost.exe", "svchost.exe", 1.0);
    n.on_anomalies(&[impersonation], 2.0, true, Lang::En);
    assert_eq!(calls.get(), 1);
}
