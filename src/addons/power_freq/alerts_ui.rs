//! The alerts as the add-on handles them: its commands (add, delete,
//! which rows are alerted), the watcher it keeps in step with them, and
//! their list in Settings › Power & Freq. The rules and their evaluator
//! are in [`super::alerts`].

use super::*;

impl PowerFreq {
    /// Alerts are offered: their line in [`crate::addons::FEATURE_TIERS`]
    /// ([`alerts::TIER_ID`]) is Free and this system shows notifications
    /// (an alert is one).
    pub fn alerts_offered(&self) -> bool {
        self.alerts_here() && (self.tiers.0)(alerts::TIER_ID) == Tier::Free
    }

    /// The alerts set in Settings.
    #[cfg(test)]
    pub fn alerts(&self) -> &[alerts::Rule] {
        &self.alerts
    }

    /// "Add alert": a new alert on the package temperature (the user then
    /// picks the sensor, the side, the value and the duration).
    pub fn add_alert(&mut self) {
        if !self.alerts_offered() {
            return;
        }
        self.alerts.push(alerts::Rule::new(PACKAGE_TEMPERATURE));
        self.sync_alerts();
    }

    /// The sensor `id` has a triggered alert (its row is highlighted).
    #[cfg(test)]
    pub fn alerted(&self, id: &str) -> bool {
        self.alerted_ids().contains(id)
    }

    /// The metric ids with a triggered alert.
    pub(super) fn alerted_ids(&self) -> BTreeSet<String> {
        let tracked = self.watcher.as_ref().map(|w| w.tracked()).unwrap_or_default();
        tracked.into_iter().filter(|t| t.status.active).map(|t| t.rule.metric).collect()
    }

    /// Starts, updates or ends the alerts' watcher: it runs while the
    /// add-on is on, alerts are offered and at least one alert exists.
    pub(super) fn sync_alerts(&mut self) {
        let context = match &self.context {
            Some(c) if self.on && self.alerts_offered() && !self.alerts.is_empty() => c,
            _ => {
                self.watcher = None;
                return;
            }
        };
        match &self.watcher {
            Some(w) => {
                if w.rules() != self.alerts {
                    w.set_rules(self.alerts.clone());
                }
                w.set_fahrenheit(self.fahrenheit);
            }
            None => self.watcher = Some(watch::Watcher::start(context, self.alerts.clone(), self.fahrenheit)),
        }
    }

    /// "Delete" on the alert at `index`.
    pub fn delete_alert(&mut self, index: usize) {
        if index < self.alerts.len() {
            self.alerts.remove(index);
        }
        self.sync_alerts();
    }

    /// Settings › Power & Freq › Alerts: the list (sensor, above / below,
    /// value in the user's unit, duration, Delete, what it is doing) and
    /// "Add alert".
    pub(super) fn alerts_section(&mut self, ui: &mut Ui, page: &mut PageContext) {
        let (sub, fahrenheit) = (page.sub_text(), page.settings.fahrenheit);
        let t = theme::of_ui(ui);
        ui.add_space(8.0);
        ui.label(RichText::new(tr("powerFreq.alerts.title")).strong());
        ui.label(
            RichText::new(tr("powerFreq.alerts.about"))
                .size(11.0)
                .color(sub),
        );
        if !self.alerts_offered() {
            ui.label(RichText::new(tr(NOT_INCLUDED)).size(11.0).color(sub));
            return;
        }
        if let Some(why) = self.watcher.as_ref().and_then(|w| w.problem()) {
            ui.label(RichText::new(why).size(11.0).color(t.red));
        }
        // The alerts still trigger and show here when the system could not
        // show their notification: say why it did not.
        if let Some(why) = self.notification_problem() {
            ui.label(RichText::new(why).size(11.0).color(t.amber));
        }
        let now = crate::platform::local_secs();
        let frame = self.watcher.as_ref().and_then(|w| w.frame());
        let tracked = self.watcher.as_ref().map(|w| w.tracked()).unwrap_or_default();
        let mut delete = None;
        for (i, rule) in self.alerts.iter_mut().enumerate() {
            let reading = frame.as_deref().and_then(|f| f.reading(&rule.metric));
            let unit = reading.map(|r| r.unit).or((rule.metric == PACKAGE_TEMPERATURE).then_some(Unit::Celsius));
            ui.horizontal(|ui| {
                let name = reading.map(alerts::sensor_name).unwrap_or_else(|| rule.metric.clone());
                egui::ComboBox::from_id_salt(("power_alert_sensor", i)).width(240.0).selected_text(name).show_ui(ui, |ui| {
                    let Some(f) = frame.as_deref() else {
                        ui.label(RichText::new(tr(WAITING)).color(sub));
                        return;
                    };
                    for r in f.readings().filter(|r| alerts::alertable(r.unit)) {
                        if ui.selectable_label(r.id == rule.metric, alerts::sensor_name(r)).clicked() && r.id != rule.metric {
                            if Some(r.unit) != unit {
                                // Another kind of value: start from its reading.
                                rule.threshold = r.value.unwrap_or(0.0);
                            }
                            rule.metric = r.id.clone();
                        }
                    }
                });
                egui::ComboBox::from_id_salt(("power_alert_side", i)).width(70.0).selected_text(rule.comparison.word()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut rule.comparison, alerts::Comparison::Above, alerts::Comparison::Above.word());
                    ui.selectable_value(&mut rule.comparison, alerts::Comparison::Below, alerts::Comparison::Below.word());
                });
                match unit {
                    Some(unit) => {
                        let mut value = alerts::shown(unit, rule.threshold, fahrenheit);
                        if ui.add(egui::DragValue::new(&mut value).speed(0.1).max_decimals(2)).changed() {
                            rule.threshold = alerts::stored(unit, value, fahrenheit);
                        }
                        ui.label(alerts::entry_unit(unit, fahrenheit));
                    }
                    None => {
                        ui.label(RichText::new(tr(WAITING)).color(sub));
                    }
                }
                ui.label(tr("powerFreq.alerts.for"));
                ui.add(egui::DragValue::new(&mut rule.duration_s).range(0..=alerts::MAX_DURATION_S).suffix(" s"));
                if outline_button(ui, tr("powerFreq.alerts.delete"), true).clicked() {
                    delete = Some(i);
                }
            });
            match tracked.iter().find(|tr| tr.rule == *rule).map(|tr| &tr.status) {
                Some(alerts::Status { quiet: Some(why), .. }) => {
                    ui.label(RichText::new(tf("powerFreq.alerts.quiet", &[("reason", why)])).size(11.0).color(t.amber));
                }
                Some(alerts::Status { active: true, last_triggered, .. }) => {
                    ui.label(RichText::new(alerts::triggered_text(*last_triggered, now)).size(11.0).color(t.red));
                }
                Some(alerts::Status { last_triggered: Some(at), .. }) => {
                    ui.label(RichText::new(alerts::last_triggered_text(*at, now)).size(11.0).color(sub));
                }
                _ => {}
            }
        }
        self.fahrenheit = fahrenheit;
        if let Some(i) = delete {
            self.delete_alert(i);
        }
        if outline_button(ui, tr("powerFreq.alerts.add"), true).clicked() {
            self.add_alert();
        }
        self.sync_alerts();
    }

    /// Why the last notification could not be shown, while alerts exist.
    pub(super) fn notification_problem(&self) -> Option<String> {
        if self.alerts.is_empty() {
            return None;
        }
        self.context.as_ref().and_then(|c| c.notify_problem())
    }

    /// This system shows notifications, so it has alerts at all; where it
    /// does not, they are hidden, never greyed out (ADR-0001).
    pub(super) fn alerts_here(&self) -> bool {
        self.availability().is_available(SystemFacility::Notifications)
    }
}
