//! The protocol a motor answered, shown next to its IDs.
use dm_motor::v0::{DeviceInfo, version_text};
use dm_motor::{Detection, Protocol, Side};
use eframe::egui;

/// A headline naming the protocol and the replies that established it.
pub(super) fn describe(detection: &Detection) -> (&'static str, Vec<String>) {
    match &detection.protocol {
        Protocol::V0 { side, info } => {
            let (headline, source) = match side {
                Side::Normal(pair) => ("V0 protocol", format!("answered at destination {pair}")),
                Side::Boot => ("V0 bootloader only", "answered on boot ID 7FE".into()),
            };
            (headline, [vec![source], device_info(info)].concat())
        }
        Protocol::Legacy {
            application,
            bootloader,
        } => (
            "Legacy protocol",
            vec![
                format!("firmware {}", legacy_version(application)),
                format!("bootloader {}", legacy_version(bootloader)),
            ],
        ),
        Protocol::Undetermined {
            application,
            bootloader,
        } => {
            let reply = |v: &Option<[u8; 4]>| v.as_ref().map_or("no reply".into(), legacy_version);
            (
                "Protocol undetermined",
                vec![
                    "no V0 device information".into(),
                    format!("firmware {}", reply(application)),
                    format!("bootloader {}", reply(bootloader)),
                ],
            )
        }
    }
}

fn device_info(info: &DeviceInfo) -> Vec<String> {
    let application = if info.without_application() {
        "none".into()
    } else {
        version_text(info.application)
    };
    let mut facts = vec![
        format!("application {application}"),
        format!("bootloader {}", version_text(info.bootloader)),
        format!("hardware {}", version_text(info.hardware)),
    ];
    for text in [&info.hardware_info, &info.device_info] {
        if !text.is_empty() {
            facts.push(text.clone());
        }
    }
    facts
}

/// Legacy versions are ASCII on many firmware versions, otherwise a number.
pub(super) fn legacy_version(raw: &[u8; 4]) -> String {
    let used = raw.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    if used > 0 && raw[..used].iter().all(u8::is_ascii_graphic) {
        return String::from_utf8_lossy(&raw[..used]).into_owned();
    }
    u32::from_le_bytes(*raw).to_string()
}

pub(super) fn show(ui: &mut egui::Ui, detection: &Detection) {
    let (headline, facts) = describe(detection);
    ui.horizontal_wrapped(|ui| {
        ui.strong(headline);
        ui.label(facts.join(" · "));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use can::StandardId;
    use dm_motor::{Motor, v0::Pair};

    fn detection(protocol: Protocol) -> Detection {
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        Detection { motor, protocol }
    }

    #[test]
    fn names_the_answer_and_the_versions() {
        let legacy = detection(Protocol::Legacy {
            application: *b"6620",
            bootloader: [0; 4],
        });
        assert_eq!(
            describe(&legacy),
            (
                "Legacy protocol",
                vec!["firmware 6620".into(), "bootloader 0".into()]
            )
        );
        let info = DeviceInfo {
            hardware: 0x0100_0000,
            bootloader: 0x0102_0000,
            application: u32::MAX,
            hardware_info: String::new(),
            device_info: "M".into(),
        };
        let normal = detection(Protocol::V0 {
            side: Side::Normal(Pair(2, 1)),
            info: info.clone(),
        });
        let (headline, facts) = describe(&normal);
        assert_eq!(headline, "V0 protocol");
        assert_eq!(
            facts,
            [
                "answered at destination (2,1)",
                "application none",
                "bootloader 1.2.0.0",
                "hardware 1.0.0.0",
                "M"
            ]
        );
        let partial = detection(Protocol::Undetermined {
            application: None,
            bootloader: Some([1, 0, 0, 0]),
        });
        assert_eq!(
            describe(&partial).1[1..],
            ["firmware no reply", "bootloader 1"]
        );
    }

    /// The register page creates an empty table for the target while the
    /// detection runs; the registers are read anyway.
    #[test]
    fn a_selected_motor_is_detected_once_and_then_read() {
        use super::super::{App, Command, Source, wait};
        use crate::simulator::Profile;
        for (profile, headline) in [
            (Profile::V0, "V0 protocol"),
            (Profile::Dm3520, "Legacy protocol"),
        ] {
            let mut app = App::new(Source::Simulation);
            app.profile = profile;
            app.connect();
            wait(&mut app, |app| app.connected());
            app.only_mut().submit(Command::Discover);
            wait(&mut app, |app| app.target().is_some());
            let motor = app.target().unwrap();
            app.only_mut().panels.entry(motor).or_default();
            wait(&mut app, |app| !app.only().busy);
            let c = app.only();
            assert_eq!(describe(&c.protocols[&motor]).0, headline);
            assert!(c.panels[&motor].limits().is_some(), "{}", c.status);
        }
    }
}
