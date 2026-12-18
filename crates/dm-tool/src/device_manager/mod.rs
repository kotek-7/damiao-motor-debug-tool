//! Links of the operating system. Changes run in a separate privileged
//! process: this executable, started through polkit.
mod linux;
pub mod timing;
pub use linux::run;
#[cfg(feature = "gui")]
pub use linux::{
    Reported, attached_slcan, driver, fd_supported, reported_timing, request, serial_ports,
    usb_identity,
};

use clap::Subcommand;
use timing::Timing;

#[derive(Subcommand, Clone, Debug, PartialEq)]
pub enum Action {
    /// Start a link, or restart it with other bit rates or bit timing.
    #[command(
        after_help = "Example: dm-tool link up can0 --timing brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1"
    )]
    Up {
        /// CAN link name.
        name: String,
        /// Bit rate in bit/s. Omit to keep the current one.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1_000_000))]
        bitrate: Option<u32>,
        /// Data bit rate in bit/s. Enables CAN FD.
        #[arg(long, requires = "bitrate", value_parser = clap::value_parser!(u32).range(1..=8_000_000))]
        data_bitrate: Option<u32>,
        /// Arbitration bit timing in time quanta of the link's clock, instead of a bit rate.
        #[arg(
            long,
            conflicts_with = "bitrate",
            value_name = "brp=N,prop-seg=N,phase-seg1=N,phase-seg2=N,sjw=N"
        )]
        timing: Option<Timing>,
        /// Data phase bit timing. Enables CAN FD.
        #[arg(
            long,
            requires = "timing",
            value_name = "brp=N,prop-seg=N,phase-seg1=N,phase-seg2=N,sjw=N"
        )]
        data_timing: Option<Timing>,
    },
    /// Stop a link.
    Down {
        /// CAN link name.
        name: String,
    },
    /// Create and start a virtual link.
    AddVcan {
        /// CAN link name.
        name: String,
    },
    /// Delete a virtual link.
    DeleteVcan {
        /// CAN link name.
        name: String,
    },
    /// Attach a serial SLCAN adapter and start its link.
    AttachSlcan {
        /// Serial port, for example /dev/ttyACM0.
        port: String,
        /// CAN link name.
        name: String,
        /// Bit rate in bit/s.
        #[arg(long, value_parser = slcan_rate)]
        bitrate: u32,
    },
    /// Detach a serial SLCAN adapter attached by this tool.
    DetachSlcan {
        /// CAN link name.
        name: String,
    },
}

/// The SLCAN setup commands S0 to S8, in order.
pub const SLCAN_RATES: [u32; 9] = [
    10_000, 20_000, 50_000, 100_000, 125_000, 250_000, 500_000, 800_000, 1_000_000,
];

fn slcan_rate(text: &str) -> Result<u32, String> {
    text.parse()
        .ok()
        .filter(|rate| SLCAN_RATES.contains(rate))
        .ok_or_else(|| format!("expected one of {SLCAN_RATES:?}"))
}

#[cfg(feature = "gui")]
impl Action {
    pub fn link(&self) -> &str {
        match self {
            Self::Up { name, .. }
            | Self::Down { name }
            | Self::AddVcan { name }
            | Self::DeleteVcan { name }
            | Self::AttachSlcan { name, .. }
            | Self::DetachSlcan { name } => name,
        }
    }

    fn arguments(&self) -> Vec<String> {
        let mut args: Vec<String> = vec!["link".into()];
        let (command, options) = match self {
            Self::Up {
                bitrate,
                data_bitrate,
                timing,
                data_timing,
                ..
            } => {
                let option = |name: &str, v: Option<String>| v.map(|v| format!("--{name}={v}"));
                let text = |v: &Option<u32>| v.map(|v| v.to_string());
                let segments = |v: &Option<Timing>| v.map(|v| v.to_string());
                let options = [
                    option("bitrate", text(bitrate)),
                    option("data-bitrate", text(data_bitrate)),
                    option("timing", segments(timing)),
                    option("data-timing", segments(data_timing)),
                ];
                ("up", options.into_iter().flatten().collect())
            }
            Self::Down { .. } => ("down", vec![]),
            Self::AddVcan { .. } => ("add-vcan", vec![]),
            Self::DeleteVcan { .. } => ("delete-vcan", vec![]),
            Self::AttachSlcan { bitrate, .. } => {
                ("attach-slcan", vec![format!("--bitrate={bitrate}")])
            }
            Self::DetachSlcan { .. } => ("detach-slcan", vec![]),
        };
        args.push(command.into());
        args.extend(options);
        args.push("--".into());
        if let Self::AttachSlcan { port, .. } = self {
            args.push(port.clone());
        }
        args.push(self.link().to_owned());
        args
    }
}

#[cfg(all(test, feature = "gui"))]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Link {
        #[command(subcommand)]
        action: Action,
    }

    #[test]
    fn the_privileged_process_receives_the_same_action() {
        let name = || "-can0".to_owned();
        let segments = |brp| Timing {
            brp,
            prop_seg: 6,
            phase_seg1: 7,
            phase_seg2: 2,
            sjw: 1,
        };
        for action in [
            Action::Up {
                name: name(),
                bitrate: None,
                data_bitrate: None,
                timing: None,
                data_timing: None,
            },
            Action::Up {
                name: name(),
                bitrate: Some(1_000_000),
                data_bitrate: Some(5_000_000),
                timing: None,
                data_timing: None,
            },
            Action::Up {
                name: name(),
                bitrate: None,
                data_bitrate: None,
                timing: Some(segments(3)),
                data_timing: Some(segments(1)),
            },
            Action::Down { name: name() },
            Action::AddVcan { name: name() },
            Action::DeleteVcan { name: name() },
            Action::AttachSlcan {
                port: "/dev/ttyACM0".into(),
                name: name(),
                bitrate: 500_000,
            },
            Action::DetachSlcan { name: name() },
        ] {
            let parsed = Link::try_parse_from(action.arguments()).unwrap();
            assert_eq!(parsed.action, action);
        }
        let both = [
            "link",
            "up",
            "can0",
            "--bitrate=1000000",
            "--timing=brp=1,prop-seg=1,phase-seg1=1,phase-seg2=1,sjw=1",
        ];
        assert!(Link::try_parse_from(both).is_err());
    }
}
