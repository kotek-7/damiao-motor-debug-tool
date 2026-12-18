use can::{Channel, Frame, Origin, Reception, StandardId, TransportError};
use dm_motor::{
    Controller,
    canopen::{
        AbortCode, Access, ByteOrder, DataType, Dictionary, Direction, Mapped, NmtCommand,
        NmtState, Node, Pdo, PdoConfig, PdoError, SdoError, Transfer, heartbeat,
    },
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Answers each sent frame with the next scripted receptions.
#[derive(Default)]
struct Script {
    answers: VecDeque<Vec<Reception>>,
    queue: VecDeque<Reception>,
    sent: Vec<Vec<u8>>,
}
impl Channel for Script {
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(None)
    }
    fn send(&mut self, frame: &Frame, _: Instant) -> Result<(), TransportError> {
        assert!(frame.id().eq(&StandardId::new(0x605).unwrap().into()));
        self.sent.push(frame.data().to_vec());
        self.queue
            .extend(self.answers.pop_front().unwrap_or_default());
        Ok(())
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.queue.pop_front().ok_or(TransportError::Timeout)
    }
}

fn bus(id: u16, data: &[u8]) -> Reception {
    Reception {
        origin: Origin::Bus,
        frame: Frame::classic(StandardId::new(id).unwrap(), data).unwrap(),
        timestamp: None,
    }
}
fn node() -> Node {
    Node::new(5).unwrap()
}
fn run(
    transfer: Transfer,
    answers: Vec<Vec<Reception>>,
) -> (Result<Vec<u8>, SdoError>, Vec<Vec<u8>>) {
    let mut controller = Controller::new(Script {
        answers: answers.into(),
        ..Default::default()
    });
    let result = controller.sdo(transfer, Duration::from_millis(20), |_| {});
    (result, std::mem::take(&mut controller.channel().sent))
}

#[test]
fn expedited_uploads_of_one_two_and_four_bytes() {
    for (command, value) in [
        (0x4f, vec![0x12]),
        (0x4b, vec![0x34, 0x12]),
        (0x43, vec![0x78, 0x56, 0x34, 0x12]),
    ] {
        let mut reply = vec![command, 0x00, 0x10, 0x00, 0, 0, 0, 0];
        reply[4..4 + value.len()].copy_from_slice(&value);
        let (result, sent) = run(
            Transfer::upload(node(), 0x1000, 0),
            vec![vec![bus(0x585, &reply)]],
        );
        assert_eq!(result.unwrap(), value);
        assert_eq!(sent, [[0x40, 0x00, 0x10, 0x00, 0, 0, 0, 0]]);
    }
}

#[test]
fn expedited_downloads_of_one_two_and_four_bytes() {
    for (command, value) in [
        (0x2f, vec![0x01]),
        (0x2b, vec![0xe8, 0x03]),
        (0x23, vec![0x01, 0x02, 0x00, 0x80]),
    ] {
        let ack = [0x60, 0x17, 0x10, 0x00, 0, 0, 0, 0];
        let (result, sent) = run(
            Transfer::download(node(), 0x1017, 0, value.clone()),
            vec![vec![bus(0x585, &ack)]],
        );
        assert_eq!(result.unwrap(), Vec::<u8>::new());
        let mut request = vec![command, 0x17, 0x10, 0x00, 0, 0, 0, 0];
        request[4..4 + value.len()].copy_from_slice(&value);
        assert_eq!(sent, [request]);
    }
}

#[test]
fn segmented_upload_alternates_the_toggle_and_checks_the_size() {
    let answers = vec![
        vec![bus(0x585, &[0x41, 0x08, 0x10, 0x00, 10, 0, 0, 0])],
        vec![bus(
            0x585,
            &[0x00, b'D', b'M', b' ', b's', b'i', b'm', b'u'],
        )],
        vec![bus(0x585, &[0x19, b'l', b'a', b't', 0, 0, 0, 0])],
    ];
    let (result, sent) = run(Transfer::upload(node(), 0x1008, 0), answers);
    assert_eq!(result.unwrap(), b"DM simulat");
    assert_eq!(
        sent,
        [
            vec![0x40, 0x08, 0x10, 0x00, 0, 0, 0, 0],
            vec![0x60, 0, 0, 0, 0, 0, 0, 0],
            vec![0x70, 0, 0, 0, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn segmented_download_sends_seven_bytes_per_segment() {
    let data: Vec<u8> = (1..=10).collect();
    let answers = vec![
        vec![bus(0x585, &[0x60, 0x21, 0x10, 0x00, 0, 0, 0, 0])],
        vec![bus(0x585, &[0x20, 0, 0, 0, 0, 0, 0, 0])],
        vec![bus(0x585, &[0x30, 0, 0, 0, 0, 0, 0, 0])],
    ];
    let (result, sent) = run(Transfer::download(node(), 0x1021, 0, data), answers);
    assert!(result.is_ok());
    assert_eq!(
        sent,
        [
            vec![0x21, 0x21, 0x10, 0x00, 10, 0, 0, 0],
            vec![0x00, 1, 2, 3, 4, 5, 6, 7],
            vec![0x19, 8, 9, 10, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn a_server_abort_carries_its_code_and_meaning() {
    let abort = [0x80, 0x00, 0x30, 0x01, 0x00, 0x00, 0x02, 0x06];
    let (result, sent) = run(
        Transfer::upload(node(), 0x3000, 1),
        vec![vec![bus(0x585, &abort)]],
    );
    let error = result.unwrap_err();
    assert_eq!(error, SdoError::Aborted(AbortCode(0x0602_0000)));
    assert_eq!(
        error.to_string(),
        "Node aborted: 0x06020000 Object does not exist in the object dictionary"
    );
    assert_eq!(sent.len(), 1, "an abort is not answered");
}

#[test]
fn a_timeout_aborts_the_transfer_on_the_bus() {
    let (result, sent) = run(Transfer::upload(node(), 0x1000, 0), vec![]);
    assert_eq!(result.unwrap_err(), SdoError::Timeout);
    assert_eq!(sent[1], [0x80, 0x00, 0x10, 0x00, 0x00, 0x00, 0x04, 0x05]);
}

#[test]
fn motor_feedback_echoes_and_other_objects_are_not_taken_as_the_response() {
    let mut echo = bus(0x585, &[0x4f, 0x00, 0x10, 0x00, 9, 0, 0, 0]);
    echo.origin = Origin::OwnEcho;
    let answers = vec![vec![
        echo,
        bus(0x002, &[0x11, 0x80, 0x00, 0x80, 0x07, 0xff, 0x1e, 0x23]),
        bus(0x586, &[0x4f, 0x00, 0x10, 0x00, 8, 0, 0, 0]),
        bus(0x585, &[0x4f, 0x01, 0x10, 0x00, 7, 0, 0, 0]),
        bus(0x585, &[0x4f, 0x00, 0x10, 0x00, 6, 0, 0, 0]),
    ]];
    let (result, _) = run(Transfer::upload(node(), 0x1000, 0), answers);
    assert_eq!(result.unwrap(), [6]);
}

#[test]
fn a_repeated_toggle_is_rejected_with_an_abort() {
    let answers = vec![
        vec![bus(0x585, &[0x41, 0x08, 0x10, 0x00, 14, 0, 0, 0])],
        vec![bus(0x585, &[0x00, 1, 2, 3, 4, 5, 6, 7])],
        vec![bus(0x585, &[0x00, 1, 2, 3, 4, 5, 6, 7])],
    ];
    let (result, sent) = run(Transfer::upload(node(), 0x1008, 0), answers);
    assert_eq!(
        result.unwrap_err(),
        SdoError::Rejected(AbortCode(0x0503_0000))
    );
    assert_eq!(sent[3], [0x80, 0x08, 0x10, 0x00, 0x00, 0x00, 0x03, 0x05]);
}

#[test]
fn nmt_addresses_one_node_or_all_and_heartbeats_need_one_byte() {
    let start = NmtCommand::Start.frame(Some(Node::new(2).unwrap()));
    assert_eq!(start.id(), StandardId::ZERO.into());
    assert_eq!(start.data(), [0x01, 0x02]);
    assert_eq!(
        NmtCommand::ResetCommunication.frame(None).data(),
        [0x82, 0x00]
    );
    let frame = |id: u16, data: &[u8]| Frame::classic(StandardId::new(id).unwrap(), data).unwrap();
    assert_eq!(
        heartbeat(&frame(0x702, &[0x05])),
        Some((Node::new(2).unwrap(), NmtState::Operational))
    );
    assert_eq!(
        heartbeat(&frame(0x77f, &[0x00])),
        Some((Node::new(127).unwrap(), NmtState::BootUp))
    );
    assert_eq!(
        heartbeat(&frame(0x703, &[0xff])).unwrap().1,
        NmtState::PreOperational,
        "the node guarding toggle bit is ignored"
    );
    assert_eq!(heartbeat(&frame(0x702, &[5, 0, 0, 0, 0, 0, 0, 0])), None);
    assert_eq!(heartbeat(&frame(0x700, &[0x05])), None);
    assert_eq!(heartbeat(&frame(0x7ff, &[0x05])), None);
    let rtr = Frame::remote(StandardId::new(0x702).unwrap(), 1).unwrap();
    assert_eq!(heartbeat(&rtr), None);
}

fn entry(index: u16, sub: u8, bits: u8) -> Mapped {
    Mapped { index, sub, bits }
}

#[test]
fn pdo_mapping_follows_the_cia_301_procedure_byte_for_byte() {
    let pdo = Pdo {
        direction: Direction::Receive,
        number: 2,
    };
    assert_eq!((pdo.communication(), pdo.mapping()), (0x1401, 0x1601));
    let config = PdoConfig {
        enabled: true,
        entries: vec![
            entry(0x6040, 0, 16),
            entry(0x607a, 0, 32),
            entry(0x6060, 0, 8),
        ],
    };
    let writes = dm_motor::canopen::apply_writes(pdo, 0x8000_0302, &config).unwrap();
    let expected: Vec<(u16, u8, Vec<u8>)> = vec![
        (0x1401, 1, vec![0x02, 0x03, 0x00, 0x80]),
        (0x1601, 0, vec![0]),
        (0x1601, 1, vec![0x10, 0x00, 0x40, 0x60]),
        (0x1601, 2, vec![0x20, 0x00, 0x7a, 0x60]),
        (0x1601, 3, vec![0x08, 0x00, 0x60, 0x60]),
        (0x1601, 0, vec![3]),
        (0x1401, 1, vec![0x02, 0x03, 0x00, 0x00]),
    ];
    assert_eq!(writes, expected);
    let disabled = PdoConfig {
        enabled: false,
        ..config
    };
    let writes = dm_motor::canopen::apply_writes(pdo, 0x0000_0302, &disabled).unwrap();
    assert_eq!(writes.last().unwrap(), &(0x1601, 0, vec![3]));
}

#[test]
fn eight_bytes_fit_a_pdo_and_more_are_refused_before_sending() {
    let full = vec![entry(0x607a, 0, 32), entry(0x60ff, 0, 32)];
    assert_eq!(dm_motor::canopen::check_length(&full), Ok(64));
    let over = PdoConfig {
        enabled: true,
        entries: vec![
            entry(0x607a, 0, 32),
            entry(0x60ff, 0, 32),
            entry(0x6060, 0, 8),
        ],
    };
    let mut controller = Controller::new(Script::default());
    let pdo = Pdo {
        direction: Direction::Transmit,
        number: 1,
    };
    let error = controller
        .apply_pdo(node(), pdo, &over, Duration::from_millis(5), |_| {})
        .unwrap_err();
    assert!(matches!(error, PdoError::TooLong(_)));
    assert_eq!(
        error.to_string(),
        "72 bits mapped; a PDO carries at most 64 bits (8 bytes)"
    );
    assert!(controller.channel().sent.is_empty());
}

const EDS: &str = "\
; comment
[FileInfo]
FileName=sample.eds

[MandatoryObjects]
SupportedObjects=1
1=0x1000

[1000]
ParameterName=Device type
ObjectType=0x7
DataType=0x0007
AccessType=ro
DefaultValue=0x00020192
PDOMapping=0

[1018]
ParameterName=Identity object
ObjectType=0x9
SubNumber=2

[1018sub0]
ParameterName=Highest sub-index supported
ObjectType=0x7
DataType=0x0005
AccessType=ro
DefaultValue=1

[1018sub1]
ParameterName=Vendor-ID
ObjectType=0x7
DataType=0x0007
AccessType=ro
DefaultValue=0x000001A3

[1800sub1]
ParameterName=COB-ID used by TPDO
DataType=0x0007
AccessType=rw
DefaultValue=$NODEID+0x180

[1800]
ParameterName=TPDO communication parameter
ObjectType=0x9

[6041]
parametername=Statusword
datatype=6
accesstype=RO
pdomapping=1

[1F80]
ParameterName=Process data
ObjectType=0x8
CompactSubObj=2
DataType=0x0004
AccessType=rww
PDOMapping=1

[1F80Name]
NrOfEntries=1
1=First value
";

#[test]
fn an_eds_expands_variables_records_and_compact_arrays() {
    let d = Dictionary::parse(EDS).unwrap();
    let indexes: Vec<_> = d.objects.iter().map(|o| o.index).collect();
    assert_eq!(indexes, [0x1000, 0x1018, 0x1800, 0x1f80, 0x6041]);
    let device = d.entry(0x1000, 0).unwrap();
    assert_eq!(device.data_type, DataType::Unsigned32);
    assert_eq!(device.access, Access::ReadOnly);
    assert_eq!(d.object(0x1018).unwrap().entries.len(), 2);
    assert_eq!(d.entry(0x1018, 1).unwrap().name, "Vendor-ID");
    assert_eq!(d.entry(0x1800, 1).unwrap().default, "$NODEID+0x180");
    let status = d.entry(0x6041, 0).unwrap();
    assert!(status.pdo_mapping && status.data_type == DataType::Unsigned16);
    let compact = &d.object(0x1f80).unwrap().entries;
    let names: Vec<_> = compact.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Number of entries", "First value", "Process data2"]);
    assert!(compact[2].access.writable() && compact[2].data_type == DataType::Integer32);
}

#[test]
fn an_invalid_eds_names_the_section_at_fault() {
    for (source, message) in [
        ("[FileInfo]\nFileName=x\n", "no object dictionary entries"),
        ("not an ini file at all", "no object dictionary entries"),
        (
            "[1000]\nParameterName=Device type\nAccessType=ro\n",
            "[1000] DataType is missing",
        ),
        (
            "[1000]\nParameterName=Device type\nDataType=0xZZ\nAccessType=ro\n",
            "[1000] DataType \"0xZZ\" is not a number",
        ),
        (
            "[1000]\nParameterName=Device type\nDataType=7\nAccessType=maybe\n",
            "[1000] AccessType \"maybe\" is unknown",
        ),
        (
            "[2000sub1]\nParameterName=x\nDataType=7\nAccessType=ro\n",
            "[2000sub1] no object [2000]",
        ),
    ] {
        assert_eq!(Dictionary::parse(source).unwrap_err().to_string(), message);
    }
}

#[test]
fn values_follow_the_chosen_type_and_byte_order() {
    use ByteOrder::{Big, Little};
    assert_eq!(
        DataType::Unsigned16.encode("0x1234", Little),
        Ok(vec![0x34, 0x12])
    );
    assert_eq!(
        DataType::Unsigned16.encode("4660", Big),
        Ok(vec![0x12, 0x34])
    );
    assert_eq!(DataType::Integer8.encode("-1", Little), Ok(vec![0xff]));
    assert!(DataType::Unsigned8.encode("256", Little).is_err());
    assert!(DataType::Integer16.encode("-32769", Little).is_err());
    assert_eq!(
        DataType::Real32.encode("1.5", Little),
        Ok(1.5f32.to_le_bytes().to_vec())
    );
    assert_eq!(
        DataType::VisibleString.encode("abc", Big),
        Ok(b"abc".to_vec())
    );
    assert_eq!(
        DataType::OctetString.encode("01 0a ff", Little),
        Ok(vec![1, 10, 255])
    );
    assert_eq!(
        DataType::Integer24.decode(&[0xff, 0xff, 0xff], Little),
        "-1"
    );
    assert_eq!(DataType::Unsigned32.decode(&[0, 0, 1, 0], Big), "256");
    assert_eq!(
        DataType::Real32.decode(&2.5f32.to_le_bytes(), Little),
        "2.5"
    );
    assert_eq!(
        DataType::Unsigned32.decode(&[1, 2], Little),
        "01 02 · 2 bytes, UNSIGNED32 has 4"
    );
}
