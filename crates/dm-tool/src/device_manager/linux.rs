use super::{
    Action, SLCAN_RATES,
    timing::{Limits, Timing},
};
use nix::{
    errno::Errno,
    sys::signal::{Signal, kill},
    unistd::{Pid, Uid},
};
use socketcan::{
    CanCtrlMode, CanInterface, InterfaceCanParams,
    nl::{CanBitTiming, CanBitTimingConst, CanCtrlModes},
};
use std::{
    fmt::Display,
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_secs(3);

/// Name the step that failed. Earlier steps stay in effect.
fn step<T, E: Display>(name: &str, result: Result<T, E>) -> Result<T, String> {
    result.map_err(|e| format!("{name}: {e}"))
}

pub fn run(action: &Action) -> Result<(), String> {
    apply(action).map_err(|e| {
        if Uid::effective().is_root() {
            e
        } else {
            format!("{e} (administrator rights are required)")
        }
    })
}

/// Tell apart the causes the operator handles differently.
fn netlink(e: socketcan::Error) -> String {
    let errno = match &e {
        socketcan::Error::Nl(nl) => nl.errno(),
        socketcan::Error::Io(io) => io.raw_os_error(),
        _ => None,
    };
    match errno.map(Errno::from_raw) {
        Some(Errno::EOPNOTSUPP) => format!("not supported by the driver ({e})"),
        Some(Errno::EPERM | Errno::EACCES) => format!("permission denied ({e})"),
        _ => e.to_string(),
    }
}

fn apply(action: &Action) -> Result<(), String> {
    match action {
        Action::Up {
            name,
            bitrate,
            data_bitrate,
            timing,
            data_timing,
        } => {
            let link = find(name)?;
            if let Some(timing) = *timing {
                let params = step("read link", link.can_params().map_err(netlink))?;
                let request = step(
                    "check bit timing",
                    timing_request(&params, timing, *data_timing),
                )?;
                step("stop link", link.bring_down())?;
                step(
                    "set bit timing (link stopped)",
                    link.set_can_params(&request).map_err(netlink),
                )?;
            } else if let Some(bitrate) = *bitrate {
                step("stop link", link.bring_down())?;
                step(
                    "set bit rate (link stopped)",
                    set_rates(&link, bitrate, *data_bitrate).map_err(netlink),
                )?;
            }
            step("start link", link.bring_up())
        }
        Action::Down { name } => step("stop link", find(name)?.bring_down()),
        Action::AddVcan { name } => {
            let link = step("create link", CanInterface::create_vcan(name, None))?;
            step("start link", link.bring_up())
        }
        Action::DeleteVcan { name } => {
            let links = step("list links", can::interfaces())?;
            if !links.iter().any(|i| i.name == *name && i.virtual_can) {
                return Err(format!("{name} is not a virtual CAN link"));
            }
            step("delete link", find(name)?.delete().map_err(|(_, e)| e))
        }
        Action::AttachSlcan {
            port,
            name,
            bitrate,
        } => attach_slcan(port, name, *bitrate),
        Action::DetachSlcan { name } => detach_slcan(name),
    }
}

fn find(name: &str) -> Result<CanInterface, String> {
    step(name, CanInterface::open(name))
}

/// The kernel accepts FD only together with both timings.
fn set_rates(
    link: &CanInterface,
    bitrate: u32,
    data_bitrate: Option<u32>,
) -> Result<(), socketcan::Error> {
    let Some(data_bitrate) = data_bitrate else {
        if link
            .ctrlmodes()?
            .is_some_and(|m| m.has_mode(CanCtrlMode::Fd))
        {
            link.set_ctrlmode(CanCtrlMode::Fd, false)?;
        }
        return link.set_bitrate(bitrate, None);
    };
    let timing = |bitrate| {
        Some(socketcan::nl::CanBitTiming {
            bitrate,
            ..Default::default()
        })
    };
    link.set_can_params(&InterfaceCanParams {
        bit_timing: timing(bitrate),
        data_bit_timing: timing(data_bitrate),
        ctrl_mode: Some(CanCtrlModes::from_mode(CanCtrlMode::Fd, true)),
        ..Default::default()
    })
}

fn limits(c: &CanBitTimingConst) -> Limits {
    Limits {
        tseg1: c.tseg1_min..=c.tseg1_max,
        tseg2: c.tseg2_min..=c.tseg2_max,
        sjw_max: c.sjw_max,
        brp: c.brp_min..=c.brp_max,
        brp_inc: c.brp_inc,
    }
}

/// Netlink carries a time quantum and the segments; the kernel derives the
/// prescaler and checks the segments again.
fn bit_timing(timing: Timing, clock: u32) -> CanBitTiming {
    CanBitTiming {
        tq: timing.quantum(clock),
        prop_seg: timing.prop_seg,
        phase_seg1: timing.phase_seg1,
        phase_seg2: timing.phase_seg2,
        sjw: timing.sjw,
        ..Default::default()
    }
}

/// Check both phases against what the driver reports before the link is
/// stopped, so that a refused timing leaves the link as it was.
fn timing_request(
    params: &InterfaceCanParams,
    timing: Timing,
    data_timing: Option<Timing>,
) -> Result<InterfaceCanParams, String> {
    let clock = params
        .clock
        .map(|c| c.freq)
        .filter(|f| *f > 0)
        .ok_or("not supported by the driver (no clock reported)")?;
    let check = |phase: &str, timing: Timing, known: Option<&CanBitTimingConst>| {
        let limits = known
            .map(limits)
            .ok_or_else(|| format!("not supported by the driver (no {phase} timing limits)"))?;
        timing
            .check(&limits, clock)
            .map_err(|e| format!("{phase}: {e}"))?;
        Ok::<_, String>(bit_timing(timing, clock))
    };
    let fd_on = params
        .ctrl_mode
        .is_some_and(|m| m.has_mode(CanCtrlMode::Fd));
    let ctrl_mode = match data_timing {
        Some(_) => Some(CanCtrlModes::from_mode(CanCtrlMode::Fd, true)),
        None if fd_on => Some(CanCtrlModes::from_mode(CanCtrlMode::Fd, false)),
        None => None,
    };
    Ok(InterfaceCanParams {
        bit_timing: Some(check(
            "arbitration",
            timing,
            params.bit_timing_const.as_ref(),
        )?),
        data_bit_timing: data_timing
            .map(|t| check("data", t, params.data_bit_timing_const.as_ref()))
            .transpose()?,
        ctrl_mode,
        ..Default::default()
    })
}

fn exists(name: &str) -> bool {
    Path::new("/sys/class/net").join(name).exists()
}

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + SETTLE;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Holds the process ID of the `slcand` started for a link.
fn record(name: &str) -> PathBuf {
    Path::new("/run/dm-tool").join(format!("slcan-{name}"))
}

/// The recorded process, if it still is the `slcand` of this link.
fn slcand(name: &str) -> Option<i32> {
    let pid: i32 = fs::read_to_string(record(name)).ok()?.trim().parse().ok()?;
    let command = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut args = command.split(|b| *b == 0).filter(|a| !a.is_empty());
    (args.next()? == b"slcand" && args.next_back()? == name.as_bytes()).then_some(pid)
}

fn attach_slcan(port: &str, name: &str, bitrate: u32) -> Result<(), String> {
    if name.contains('/') || exists(name) {
        return Err(format!("{name} is in use or not a valid link name"));
    }
    let code = SLCAN_RATES
        .iter()
        .position(|r| *r == bitrate)
        .ok_or("unsupported SLCAN bit rate")?;
    step(
        "create /run/dm-tool",
        fs::create_dir_all(record(name).parent().unwrap()),
    )?;
    let mut daemon = step(
        "start slcand (package can-utils)",
        Command::new("slcand")
            .args(["-F", "-o", "-c", "-f", &format!("-s{code}"), port, name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn(),
    )?;
    // slcand は slcanN を作ってから改名する。カーネルは sysfs の名前を先に変え、
    // 名前引きへの登録は後から戻すため、sysfs ではなく名前引きで待つ。
    let ready = || find(name).is_ok();
    let started = wait_until(|| ready() || matches!(daemon.try_wait(), Ok(Some(_))));
    if !started || !ready() {
        let _ = daemon.kill();
        return Err(format!("slcand could not attach {port}"));
    }
    step(
        "record slcand process",
        fs::write(record(name), daemon.id().to_string()),
    )?;
    step("start link", find(name)?.bring_up())
}

fn detach_slcan(name: &str) -> Result<(), String> {
    let pid = slcand(name).ok_or_else(|| format!("{name} was not attached by this tool"))?;
    step("stop slcand", kill(Pid::from_raw(pid), Signal::SIGTERM))?;
    if !wait_until(|| !exists(name)) {
        return Err(format!("slcand did not release {name}"));
    }
    step("remove record", fs::remove_file(record(name)))
}

#[cfg(feature = "gui")]
pub fn attached_slcan(name: &str) -> bool {
    slcand(name).is_some()
}

#[cfg(feature = "gui")]
pub fn driver(name: &str) -> Option<String> {
    let link = fs::read_link(format!("/sys/class/net/{name}/device/driver")).ok()?;
    Some(link.file_name()?.to_str()?.to_owned())
}

/// The USB device that provides the link: vendor, product and serial
/// number, or the port path when the device has no serial number.
#[cfg(feature = "gui")]
pub fn usb_identity(name: &str) -> Option<String> {
    let mut dir = fs::canonicalize(format!("/sys/class/net/{name}/device")).ok()?;
    let read = |dir: &Path, file: &str| {
        let text = fs::read_to_string(dir.join(file)).ok()?;
        Some(text.trim().to_owned())
    };
    loop {
        if let (Some(vendor), Some(product)) = (read(&dir, "idVendor"), read(&dir, "idProduct")) {
            let place = match read(&dir, "serial") {
                Some(serial) => format!("serial {serial}"),
                None => format!("port {}", dir.file_name()?.to_string_lossy()),
            };
            return Some(format!("USB {vendor}:{product} {place}"));
        }
        if !dir.pop() || dir == Path::new("/sys/devices") {
            return None;
        }
    }
}

/// The bit timing a driver reports. None where it reports nothing.
#[cfg(feature = "gui")]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reported {
    pub clock: Option<u32>,
    pub limits: Option<Limits>,
    pub data_limits: Option<Limits>,
    pub current: Option<Timing>,
    pub data_current: Option<Timing>,
}

#[cfg(feature = "gui")]
pub fn reported_timing(name: &str) -> Option<Reported> {
    let params = CanInterface::open(name).ok()?.can_params().ok()?;
    let current = |t: Option<CanBitTiming>| {
        t.filter(|t| t.brp > 0).map(|t| Timing {
            brp: t.brp,
            prop_seg: t.prop_seg,
            phase_seg1: t.phase_seg1,
            phase_seg2: t.phase_seg2,
            sjw: t.sjw,
        })
    };
    Some(Reported {
        clock: params.clock.map(|c| c.freq).filter(|f| *f > 0),
        limits: params.bit_timing_const.as_ref().map(limits),
        data_limits: params.data_bit_timing_const.as_ref().map(limits),
        current: current(params.bit_timing),
        data_current: current(params.data_bit_timing),
    })
}

/// None if the driver does not report its supported modes.
#[cfg(feature = "gui")]
pub fn fd_supported(name: &str) -> Option<bool> {
    let modes = CanInterface::open(name)
        .ok()?
        .supported_ctrlmodes()
        .ok()??;
    Some(modes & CanCtrlMode::Fd.mask() != 0)
}

#[cfg(feature = "gui")]
pub fn serial_ports() -> Vec<String> {
    let Ok(entries) = fs::read_dir("/dev") else {
        return vec![];
    };
    let mut ports: Vec<_> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("ttyACM") || n.starts_with("ttyUSB"))
        .map(|n| format!("/dev/{n}"))
        .collect();
    ports.sort();
    ports
}

/// Run one action with administrator rights. Blocks until the user has
/// answered the polkit dialog and the action has finished.
#[cfg(feature = "gui")]
pub fn request(action: &Action) -> Result<(), String> {
    let executable = step("locate dm-tool", std::env::current_exe())?;
    let output = step(
        "run pkexec",
        Command::new("pkexec")
            .arg(executable)
            .args(action.arguments())
            .stdin(Stdio::null())
            .output(),
    )?;
    match output.status.code() {
        Some(0) => Ok(()),
        Some(126 | 127) => Err("authorization was cancelled or denied".into()),
        _ => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
    }
}
