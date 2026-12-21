#[path = "support/photon.rs"]
mod support;

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use openpnp::photon::protocol::{
    Command, ErrorTypes, GetFeederAddress, GetFeederAddressResponse, GetFeederId,
    GetFeederIdResponse, GetVersion, GetVersionResponse, IdentifyFeeder, IdentifyFeederResponse,
    InitializeFeeder, InitializeFeederResponse, MoveFeedBackward, MoveFeedBackwardResponse,
    MoveFeedForward, MoveFeedForwardResponse, MoveFeedStatus, MoveFeedStatusResponse, Packet,
    PacketBuilder, PhotonActuator, PhotonBus, PhotonBusInterface, ProgramFeederFloorAddress,
    ProgramFeederFloorAddressResponse, UninitializedFeedersRespond,
    UninitializedFeedersRespondResponse,
};
use support::{Responses, TestBus, UUID, UUID_BYTES, assert_assertion_failed, assert_no_mocking};

type RespondFn = Box<dyn FnMut(&str) -> Result<String>>;

struct ScriptedActuator {
    calls: Rc<RefCell<Vec<String>>>,
    respond: RespondFn,
}

impl PhotonActuator for ScriptedActuator {
    fn read(&mut self, command: &str) -> Result<String> {
        self.calls.borrow_mut().push(command.to_owned());
        (self.respond)(command)
    }
}

fn scripted_bus(
    response: Rc<RefCell<Packet>>,
) -> (PhotonBus<ScriptedActuator>, Rc<RefCell<Vec<String>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&response);
    let actuator = ScriptedActuator {
        calls: Rc::clone(&calls),
        respond: Box::new(move |command_string: &str| {
            let Some(command_packet) = Packet::decode(command_string) else {
                return Ok(String::new());
            };
            let mut response = captured.borrow_mut();
            response.packet_id = command_packet.packet_id;
            response.calculate_crc();
            Ok(response.to_byte_string())
        }),
    };
    (PhotonBus::new(0, actuator), calls)
}

fn fixed_bus(reply: &str) -> PhotonBus<ScriptedActuator> {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let reply = reply.to_owned();
    let actuator = ScriptedActuator {
        calls,
        respond: Box::new(move |_| Ok(reply.clone())),
    };
    PhotonBus::new(0, actuator)
}

fn response_packet(from_address: u8, payload: &[u8]) -> Packet {
    let mut packet = Packet {
        from_address,
        payload: payload.to_vec(),
        ..Packet::new()
    };
    packet.calculate_crc();
    packet
}

// --- PacketTest ---

#[test]
fn calling_to_byte_string_automatically_sets_payload_length_and_crc() {
    let mut packet = Packet {
        to_address: 0x2B,
        from_address: 0x13,
        packet_id: 0x47,
        payload: vec![0x03],
        ..Packet::new()
    };

    assert_eq!(0, packet.payload_length);
    assert_eq!(0, packet.crc);

    let packet_string = packet.to_byte_string();

    assert_eq!("2B1347010A03", packet_string);
    assert_eq!(0x01, packet.payload_length);
    assert_eq!(0x0A, packet.crc);
}

#[test]
fn cloning_packet() {
    let mut packet = Packet {
        to_address: 0x2B,
        from_address: 0x13,
        packet_id: 0x47,
        payload: vec![0x03],
        ..Packet::new()
    };
    packet.calculate_crc();

    let mut new_packet = packet.clone();

    assert_eq!(packet.to_address, new_packet.to_address);
    assert_eq!(packet.from_address, new_packet.from_address);
    assert_eq!(packet.packet_id, new_packet.packet_id);
    assert_eq!(packet.payload_length, new_packet.payload_length);
    assert_eq!(packet.crc, new_packet.crc);
    assert_eq!(packet.payload, new_packet.payload);
    new_packet.payload[0] = 0x04;
    assert_eq!(vec![0x03], packet.payload);
}

#[test]
fn decoding_valid_packet() {
    let packet = Packet::decode("2B1347010A03").expect("valid packet");

    assert_eq!(0x2B, packet.to_address);
    assert_eq!(0x13, packet.from_address);
    assert_eq!(0x47, packet.packet_id);
    assert_eq!(0x01, packet.payload_length);
    assert_eq!(0x0A, packet.crc);
    assert_eq!(vec![0x03], packet.payload);
}

#[test]
fn decoding_empty_string() {
    assert_eq!(None, Packet::decode(""));
}

#[test]
fn decoding_odd_length_string() {
    assert_eq!(None, Packet::decode("01234"));
}

#[test]
fn decoding_packet_with_bad_checksum() {
    // Real checksum is 0xC7, modified here to 0xC9.
    assert_eq!(None, Packet::decode("2B000001C903"));
}

#[test]
fn decoding_packet_with_too_short_length() {
    // Length should be 0x01 instead of 0x00. Checksum is valid for incorrect length.
    assert_eq!(None, Packet::decode("2B000000D203"));
}

#[test]
fn decoding_packet_with_too_long_length() {
    // Length should be 0x01 instead of 0x02. Checksum is valid for incorrect length.
    assert_eq!(None, Packet::decode("2B000002F803"));
}

#[test]
fn decoding_timeout() {
    assert_eq!(None, Packet::decode("TIMEOUT"));
}

#[test]
fn decoding_rejects_invalid_hex_and_truncated_header() {
    assert_eq!(None, Packet::decode("2B1347010A0G"));
    assert_eq!(None, Packet::decode("2B134701"));
    assert_eq!(None, Packet::decode("2B1347010A0300"));
}

#[test]
fn packet_helpers_read_uuid_and_uint16() {
    let mut payload = vec![0x00, 0x01, 0x02];
    payload.extend_from_slice(&UUID_BYTES);
    let packet = response_packet(23, &payload);
    assert_eq!(258, packet.uint16(1).expect("uint16"));
    assert_eq!(UUID, packet.uuid(3).expect("uuid"));
    assert_eq!(None, packet.uuid(4));
    assert_eq!(None, packet.uint16(payload.len() - 1));
}

#[test]
fn packet_builder_uint16_and_uuid_encoding() {
    let packet = PacketBuilder::command_full(0x2B, 0x13, 0x47, 0x03)
        .put_uint16(0x0102)
        .put_uuid(UUID)
        .expect("valid uuid")
        .to_packet();
    assert_eq!(0x2B, packet.to_address);
    assert_eq!(0x13, packet.from_address);
    assert_eq!(0x47, packet.packet_id);
    assert_eq!(15, packet.payload.len());
    assert_eq!(0x01, packet.payload[1]);
    assert_eq!(0x02, packet.payload[2]);
    assert_eq!(UUID_BYTES.as_slice(), &packet.payload[3..]);
    assert!(PacketBuilder::command(0x03, 1).put_uuid("1234").is_err());
}

#[test]
fn error_types_round_trip_and_unknown() {
    for error in [
        ErrorTypes::None,
        ErrorTypes::WrongFeederUuid,
        ErrorTypes::CouldNotReach,
        ErrorTypes::UninitializedFeeder,
        ErrorTypes::FeedingInProgress,
        ErrorTypes::Unknown,
    ] {
        assert_eq!(error, ErrorTypes::from_id(error.id()));
    }
    assert_eq!(ErrorTypes::Unknown, ErrorTypes::from_id(0x42));
}

// --- PhotonBusTest ---

#[test]
fn bus_sends_packet_in_string_form() {
    let responses = Responses::new(0);
    let generated = Rc::new(RefCell::new(responses.get_feeder_id.ok(0x42, UUID)));
    let (mut bus, calls) = scripted_bus(Rc::clone(&generated));
    let command = GetFeederId::new(0x42);

    let optional_response = bus.send(command.to_packet().unwrap()).unwrap();

    let response = optional_response.expect("bus response");
    assert_eq!(1, calls.borrow().len());
    let sent = calls.borrow()[0].clone();
    let sent_packet = Packet::decode(&sent).expect("sent packet is valid");
    assert_eq!(0x42, sent_packet.to_address);
    assert_eq!(0, sent_packet.from_address);
    assert_eq!(0, sent_packet.packet_id);
    assert_eq!(vec![0x01], sent_packet.payload);

    let expected = generated.borrow();
    assert_eq!(expected.to_address, response.to_address);
    assert_eq!(expected.from_address, response.from_address);
    assert_eq!(0, response.packet_id);
    assert_eq!(expected.payload_length, response.payload_length);
    assert_eq!(expected.payload, response.payload);
    let mut expected_command = GetFeederId::new(0x42).to_packet().unwrap();
    assert_eq!(expected_command.to_byte_string(), sent);
}

#[test]
fn bus_returns_empty_optional_if_timeout_occurs() {
    let mut bus = fixed_bus("TIMEOUT");
    let command = GetFeederId::new(0x42);
    assert_eq!(None, bus.send(command.to_packet().unwrap()).unwrap());
}

#[test]
fn bus_returns_empty_optional_if_wrong_packet_id() {
    let responses = Responses::new(0);
    let mut response = responses.get_feeder_id.ok(0x42, UUID);
    response.packet_id = 0x47;
    response.calculate_crc();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let reply = response.to_byte_string();
    let actuator = ScriptedActuator {
        calls,
        respond: Box::new(move |_| Ok(reply.clone())),
    };
    let mut bus = PhotonBus::new(0, actuator);
    let command = GetFeederId::new(0x42);
    assert_eq!(None, bus.send(command.to_packet().unwrap()).unwrap());
}

#[test]
fn bus_increments_packet_id() {
    let responses = Responses::new(0);
    let generated = Rc::new(RefCell::new(responses.get_feeder_id.ok(0x42, UUID)));
    let (mut bus, calls) = scripted_bus(Rc::clone(&generated));

    let first = bus
        .send(GetFeederId::new(0x42).to_packet().unwrap())
        .unwrap()
        .expect("first response");
    assert_eq!(0, first.packet_id);
    let first_call = calls.borrow()[0].clone();

    let second = bus
        .send(GetFeederId::new(0x42).to_packet().unwrap())
        .unwrap()
        .expect("second response");
    assert_eq!(1, second.packet_id);
    let second_call = calls.borrow()[1].clone();

    assert_ne!(first_call, second_call);
}

#[test]
fn bus_packet_id_rolls_over() {
    let responses = Responses::new(0);
    let generated = Rc::new(RefCell::new(responses.get_feeder_id.ok(0x42, UUID)));
    let (mut bus, _calls) = scripted_bus(Rc::clone(&generated));

    let mut optional_response = None;
    for _ in 0..256 {
        optional_response = bus
            .send(GetFeederId::new(0x42).to_packet().unwrap())
            .unwrap();
    }
    let response = optional_response.expect("last response before rollover");
    assert_eq!(0xFF, response.packet_id);

    let rolled = bus
        .send(GetFeederId::new(0x42).to_packet().unwrap())
        .unwrap()
        .expect("response after rollover");
    assert_eq!(0, rolled.packet_id);
}

// --- ResponsesHelperTest ---

#[test]
fn responses_errors_wrong_feeder_uuid() {
    let responses = Responses::new(0);
    let error = responses.errors.wrong_feeder_uuid(3, UUID);
    assert_eq!(3, error.from_address);
    assert_eq!(13, error.payload_length);
    let mut expected = vec![0x01];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, error.payload);
}

#[test]
fn responses_errors_could_not_reach() {
    let responses = Responses::new(0);
    let error = responses.errors.could_not_reach(7);
    assert_eq!(7, error.from_address);
    assert_eq!(1, error.payload_length);
    assert_eq!(vec![0x02], error.payload);
}

#[test]
fn responses_errors_uninitialized_feeder() {
    let responses = Responses::new(0);
    let error = responses.errors.uninitialized_feeder(11, UUID);
    assert_eq!(0, error.to_address);
    assert_eq!(11, error.from_address);
    assert_eq!(13, error.payload_length);
    let mut expected = vec![0x03];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, error.payload);
}

#[test]
fn responses_get_feeder_id_ok() {
    let responses = Responses::new(0);
    let packet = responses.get_feeder_id.ok(17, UUID);
    assert_eq!(17, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(13, packet.payload_length);
    let mut expected = vec![0x00];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, packet.payload);
}

#[test]
fn responses_initialize_feeder_ok() {
    let responses = Responses::new(0);
    let packet = responses.initialize_feeder.ok(17, UUID);
    assert_eq!(17, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(13, packet.payload_length);
    let mut expected = vec![0x00];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, packet.payload);
}

#[test]
fn responses_get_version_ok() {
    let responses = Responses::new(0);
    let packet = responses.get_version.ok(20, 1);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(2, packet.payload_length);
    assert_eq!(vec![0x00, 0x01], packet.payload);
}

#[test]
fn responses_move_feed_forward_ok() {
    let responses = Responses::new(0);
    let packet = responses.move_feed_forward.ok(20, 258);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(3, packet.payload_length);
    assert_eq!(vec![0x00, 0x01, 0x02], packet.payload);
}

#[test]
fn responses_move_feed_backward_ok() {
    let responses = Responses::new(0);
    let packet = responses.move_feed_backward.ok(20, 258);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(3, packet.payload_length);
    assert_eq!(vec![0x00, 0x01, 0x02], packet.payload);
}

#[test]
fn responses_move_feed_status_ok() {
    let responses = Responses::new(0);
    let packet = responses.move_feed_status.ok(20);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x00], packet.payload);
}

#[test]
fn responses_get_feeder_address_ok() {
    let responses = Responses::new(0);
    let packet = responses.get_feeder_address.ok(20);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x00], packet.payload);
}

#[test]
fn responses_identify_feeder_ok() {
    let responses = Responses::new(0);
    let packet = responses.identify_feeder.ok(20);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x00], packet.payload);
}

#[test]
fn responses_program_feeder_floor_ok() {
    let responses = Responses::new(0);
    let packet = responses.program_feeder_floor.ok(20);
    assert_eq!(20, packet.from_address);
    assert_eq!(0, packet.packet_id);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x00], packet.payload);
}

// --- TestBusTest ---

#[test]
fn test_bus_responds_with_reply_to_requested_command_packet() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let command_packet = GetVersion::new(0x47).to_packet().unwrap();
    let response_packet = responses.get_version.ok(0x47, 3);

    bus.when_packet(&command_packet)
        .reply(response_packet.clone());

    let optional_response = bus.send(command_packet).unwrap();
    let actual_packet = optional_response.expect("bus response");
    assert_eq!(response_packet.payload, actual_packet.payload);
    let mut expected = response_packet;
    let mut actual = actual_packet;
    assert_eq!(expected.to_byte_string(), actual.to_byte_string());
}

#[test]
fn test_bus_responds_with_reply_to_requested_command() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let get_version_command = GetVersion::new(0x47);
    let response_packet = responses.get_version.ok(0x47, 3);

    bus.when(&get_version_command)
        .reply(response_packet.clone());

    let optional_response = bus.send(get_version_command.to_packet().unwrap()).unwrap();
    let actual_packet = optional_response.expect("bus response");
    assert_eq!(response_packet.payload, actual_packet.payload);
}

#[test]
fn test_bus_responds_with_timeout() {
    let mut bus = TestBus::new();
    let command_packet = GetVersion::new(0x47).to_packet().unwrap();
    bus.when_packet(&command_packet).timeout();
    assert_eq!(None, bus.send(command_packet).unwrap());
}

#[test]
fn test_bus_responds_with_exception_if_command_has_no_reply() {
    let mut bus = TestBus::new();
    let command_packet = GetVersion::new(0x47).to_packet().unwrap();
    bus.when_packet(&command_packet);
    assert_no_mocking(bus.send(command_packet));
}

#[test]
fn test_bus_responds_with_exception_if_command_is_not_mocked_at_all() {
    let mut bus = TestBus::new();
    let command_packet = GetVersion::new(0x47).to_packet().unwrap();
    assert_no_mocking(bus.send(command_packet));
}

#[test]
fn test_bus_validates_to_address() {
    let mut bus = TestBus::new();
    let sending_packet = GetVersion::new(0x47).to_packet().unwrap();
    let mut mocking_packet = sending_packet.clone();
    mocking_packet.to_address = 0x10;
    bus.when_packet(&mocking_packet).timeout();
    assert_no_mocking(bus.send(sending_packet));
}

#[test]
fn test_bus_validates_from_address() {
    let mut bus = TestBus::new();
    let sending_packet = GetVersion::new(0x47).to_packet().unwrap();
    let mut mocking_packet = sending_packet.clone();
    mocking_packet.from_address = 0x10;
    bus.when_packet(&mocking_packet).timeout();
    assert_no_mocking(bus.send(sending_packet));
}

#[test]
fn test_bus_validates_payload_length() {
    let mut bus = TestBus::new();
    let sending_packet = GetVersion::new(0x47).to_packet().unwrap();
    let mut mocking_packet = sending_packet.clone();
    mocking_packet.payload_length = 0x02;
    bus.when_packet(&mocking_packet).timeout();
    assert_no_mocking(bus.send(sending_packet));
}

#[test]
fn test_bus_validates_payload_data_length() {
    let mut bus = TestBus::new();
    let sending_packet = GetVersion::new(0x47).to_packet().unwrap();
    let mut mocking_packet = sending_packet.clone();
    mocking_packet.payload = vec![0x03, 0x05];
    bus.when_packet(&mocking_packet).timeout();
    assert_no_mocking(bus.send(sending_packet));
}

#[test]
fn test_bus_validates_payload_data() {
    let mut bus = TestBus::new();
    let sending_packet = GetVersion::new(0x47).to_packet().unwrap();
    let mut mocking_packet = sending_packet.clone();
    mocking_packet.payload = vec![0x04];
    bus.when_packet(&mocking_packet).timeout();
    assert_no_mocking(bus.send(sending_packet));
}

#[test]
fn test_bus_adjusts_response_packet_id() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let mut command_packet = GetVersion::new(0x47).to_packet().unwrap();
    command_packet.packet_id = 0x43;
    let response_packet = responses.get_version.ok(0x47, 3);
    assert_eq!(0, response_packet.packet_id);

    bus.when_packet(&command_packet).reply(response_packet);

    let optional_response = bus.send(command_packet).unwrap();
    let actual_packet = optional_response.expect("bus response");
    assert_eq!(0x43, actual_packet.packet_id);
}

#[test]
fn test_bus_can_handle_responding_differently_to_different_sending_packets() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let first_sending_packet = GetVersion::new(0x01).to_packet().unwrap();
    let first_response_packet = responses.get_version.ok(0x01, 3);
    let second_sending_packet = GetVersion::new(0x02).to_packet().unwrap();
    let second_response_packet = responses.get_version.ok(0x02, 4);

    bus.when_packet(&first_sending_packet)
        .reply(first_response_packet.clone());
    bus.when_packet(&second_sending_packet)
        .reply(second_response_packet.clone());

    let first_optional_packet = bus.send(first_sending_packet).unwrap();
    assert_eq!(
        first_response_packet.payload,
        first_optional_packet.expect("first response").payload
    );

    let second_optional_packet = bus.send(second_sending_packet).unwrap();
    assert_eq!(
        second_response_packet.payload,
        second_optional_packet.expect("second response").payload
    );
}

#[test]
fn test_bus_will_override_reply_if_command_is_specified_again() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let first_command = GetVersion::new(5);
    let response = responses.get_version.ok(5, 1);
    bus.when(&first_command).reply(response.clone());

    let optional_packet = bus.send(first_command.to_packet().unwrap()).unwrap();
    assert_eq!(response.payload, optional_packet.expect("response").payload);

    let second_command = GetVersion::new(5);
    bus.when(&second_command).timeout();

    let optional_packet = bus.send(second_command.to_packet().unwrap()).unwrap();
    assert_eq!(None, optional_packet);
}

#[test]
fn test_bus_throws_assertion_failed_error_if_command_not_invoked() {
    let mut bus = TestBus::new();
    let command = GetVersion::new(5);
    bus.when(&command).timeout();
    assert_assertion_failed(bus.verify(&command));
}

#[test]
fn test_bus_does_not_throw_assertion_failed_error_if_command_is_invoked() {
    let mut bus = TestBus::new();
    let command = GetVersion::new(5);
    bus.when(&command).timeout();
    bus.send(command.to_packet().unwrap()).unwrap();
    bus.verify(&command).unwrap();
}

#[test]
fn test_bus_verifies_content_of_calls() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(second_command.to_packet().unwrap()).unwrap();

    assert_assertion_failed(bus.verify(&first_command));
}

#[test]
fn test_bus_verifies_order_of_calls() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(first_command.to_packet().unwrap()).unwrap();
    bus.send(second_command.to_packet().unwrap()).unwrap();
    let mut verification = bus.verify(&first_command).unwrap();
    verification.then(&second_command).unwrap();
}

#[test]
fn test_bus_will_fail_with_no_more_calls() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(first_command.to_packet().unwrap()).unwrap();
    bus.send(second_command.to_packet().unwrap()).unwrap();

    let verification = bus.verify(&first_command).unwrap();
    assert_assertion_failed(verification.nothing_else_sent());
}

#[test]
fn test_can_verify_calls_then_verify_no_more() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(first_command.to_packet().unwrap()).unwrap();
    bus.send(second_command.to_packet().unwrap()).unwrap();

    let mut verification = bus.verify(&first_command).unwrap();
    verification.then(&second_command).unwrap();
    verification.nothing_else_sent().unwrap();
}

#[test]
fn test_can_immediately_verify_no_more_calls() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.verify_nothing_sent().unwrap();
}

#[test]
fn test_can_immediately_fail_if_something_sent_and_nothing_sent() {
    let mut bus = TestBus::new();
    let command = GetVersion::new(5);
    bus.when(&command).timeout();
    bus.send(command.to_packet().unwrap()).unwrap();
    assert_assertion_failed(bus.verify_nothing_sent());
}

#[test]
fn test_call_verification_still_works_if_reply_is_changed() {
    let mut bus = TestBus::new();
    let responses = Responses::new(0);
    let command = GetVersion::new(5);
    let response_packet = responses.get_version.ok(0x47, 3);
    bus.when(&command).timeout();

    bus.send(command.to_packet().unwrap()).unwrap();
    bus.when(&command).reply(response_packet);
    bus.send(command.to_packet().unwrap()).unwrap();

    let mut verification = bus.verify(&command).unwrap();
    verification.then(&command).unwrap();
    verification.nothing_else_sent().unwrap();
}

#[test]
fn test_can_verify_in_mocked_order() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(first_command.to_packet().unwrap()).unwrap();
    bus.send(second_command.to_packet().unwrap()).unwrap();

    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn test_will_fail_verify_in_mocked_order() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(second_command.to_packet().unwrap()).unwrap();
    bus.send(first_command.to_packet().unwrap()).unwrap();

    assert_assertion_failed(bus.verify_in_mocked_order());
}

#[test]
fn test_when_relies_on_packet_content_even_if_content_changes() {
    let mut bus = TestBus::new();
    let mut packet = GetVersion::new(5).to_packet().unwrap();
    bus.when_packet(&packet).timeout();

    packet.to_address = 10;
    packet.calculate_crc();

    assert_no_mocking(bus.send(packet));
}

#[test]
fn test_verify_relies_on_packet_content_even_if_content_changes() {
    let mut bus = TestBus::new();
    let mut packet = GetVersion::new(5).to_packet().unwrap();
    bus.when_packet(&packet).timeout();
    bus.send(packet.clone()).unwrap();

    packet.to_address = 10;
    packet.calculate_crc();

    assert_assertion_failed(bus.verify_packet(&packet));
}

#[test]
fn test_verify_mocked_order_relies_on_packet_content_even_if_content_changes() {
    let mut bus = TestBus::new();
    let mut packet = GetVersion::new(5).to_packet().unwrap();
    bus.when_packet(&packet).timeout();
    bus.send(packet.clone()).unwrap();

    packet.to_address = 10;
    packet.calculate_crc();

    bus.verify_in_mocked_order().unwrap();
}

#[test]
fn test_verify_in_mocked_order_calls_nothing_else_sent() {
    let mut bus = TestBus::new();
    let first_command = GetVersion::new(5);
    let second_command = GetVersion::new(10);
    bus.when(&first_command).timeout();
    bus.when(&second_command).timeout();

    bus.send(first_command.to_packet().unwrap()).unwrap();
    bus.send(second_command.to_packet().unwrap()).unwrap();
    bus.send(first_command.to_packet().unwrap()).unwrap();

    assert_assertion_failed(bus.verify_in_mocked_order());
}

// --- Command tests ---

#[test]
fn get_feeder_address_create_command() {
    let packet = GetFeederAddress::new(UUID).to_packet().unwrap();
    assert_eq!(0xFF, packet.to_address);
    assert_eq!(13, packet.payload_length);
    let mut expected = vec![0xC0];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, packet.payload);
}

#[test]
fn get_feeder_address_decode_ok() {
    let response = GetFeederAddressResponse::from_packet(&response_packet(24, &[0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(24, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
}

#[test]
fn get_feeder_address_decode_length_too_short() {
    let response = GetFeederAddressResponse::from_packet(&response_packet(17, &[]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn get_feeder_address_decode_length_too_long() {
    let response = GetFeederAddressResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn get_feeder_id_create_command() {
    let packet = GetFeederId::new(68).to_packet().unwrap();
    assert_eq!(68, packet.to_address);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x01], packet.payload);
}

fn uuid_payload(error: u8) -> Vec<u8> {
    let mut payload = vec![error];
    payload.extend_from_slice(&UUID_BYTES);
    payload
}

#[test]
fn get_feeder_id_decode_ok() {
    let response = GetFeederIdResponse::from_packet(&response_packet(17, &uuid_payload(0x00)));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(Some(UUID.to_owned()), response.uuid);
}

#[test]
fn get_feeder_id_decode_length_too_short() {
    let mut payload = uuid_payload(0x00);
    payload.pop();
    let response = GetFeederIdResponse::from_packet(&response_packet(17, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn get_feeder_id_decode_length_too_long() {
    let mut payload = uuid_payload(0x00);
    payload.push(0xFF);
    let response = GetFeederIdResponse::from_packet(&response_packet(17, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn get_version_create_command() {
    let packet = GetVersion::new(43).to_packet().unwrap();
    assert_eq!(43, packet.to_address);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x03], packet.payload);
}

#[test]
fn get_version_decode_ok() {
    let response = GetVersionResponse::from_packet(&response_packet(23, &[0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(23, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
}

#[test]
fn get_version_decode_length_too_short() {
    let response = GetVersionResponse::from_packet(&response_packet(17, &[]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn get_version_decode_length_too_long() {
    let response = GetVersionResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn identify_feeder_create_command() {
    let packet = IdentifyFeeder::new(UUID).to_packet().unwrap();
    assert_eq!(0xFF, packet.to_address);
    assert_eq!(13, packet.payload_length);
    let mut expected = vec![0xC1];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, packet.payload);
}

#[test]
fn identify_feeder_decode_ok() {
    let response = IdentifyFeederResponse::from_packet(&response_packet(24, &[0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(24, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
}

#[test]
fn identify_feeder_decode_length_too_short() {
    let response = IdentifyFeederResponse::from_packet(&response_packet(17, &[]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn identify_feeder_decode_length_too_long() {
    let response = IdentifyFeederResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn initialize_feeder_create_command() {
    let packet = InitializeFeeder::new(39, UUID).to_packet().unwrap();
    assert_eq!(39, packet.to_address);
    assert_eq!(13, packet.payload_length);
    let mut expected = vec![0x02];
    expected.extend_from_slice(&UUID_BYTES);
    assert_eq!(expected, packet.payload);
}

#[test]
fn initialize_feeder_decode_ok() {
    let response = InitializeFeederResponse::from_packet(&response_packet(24, &uuid_payload(0x00)));
    assert_eq!(0, response.to_address);
    assert_eq!(24, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(Some(UUID.to_owned()), response.uuid);
}

#[test]
fn initialize_feeder_decode_wrong_feeder_uuid() {
    let response = InitializeFeederResponse::from_packet(&response_packet(39, &uuid_payload(0x01)));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::WrongFeederUuid), response.error);
    assert_eq!(Some(UUID.to_owned()), response.uuid);
}

#[test]
fn initialize_feeder_decode_length_too_short() {
    let mut payload = uuid_payload(0x00);
    payload.pop();
    let response = InitializeFeederResponse::from_packet(&response_packet(17, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn initialize_feeder_decode_length_too_long() {
    let mut payload = uuid_payload(0x00);
    payload.push(0xFF);
    let response = InitializeFeederResponse::from_packet(&response_packet(17, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn move_feed_backward_create_command() {
    let packet = MoveFeedBackward::new(29, 20).to_packet().unwrap();
    assert_eq!(29, packet.to_address);
    assert_eq!(2, packet.payload_length);
    assert_eq!(vec![0x05, 0x14], packet.payload);
}

#[test]
fn move_feed_backward_decode_ok() {
    let response = MoveFeedBackwardResponse::from_packet(&response_packet(23, &[0x00, 0x01, 0x02]));
    assert_eq!(0, response.to_address);
    assert_eq!(23, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(258, response.expected_time_to_feed);
}

#[test]
fn move_feed_backward_decode_uninitialized_feeder() {
    let response = MoveFeedBackwardResponse::from_packet(&response_packet(39, &[0x03, 0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::UninitializedFeeder), response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_backward_decode_motor_fault() {
    let response = MoveFeedBackwardResponse::from_packet(&response_packet(39, &[0x02, 0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::CouldNotReach), response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_backward_decode_length_too_short() {
    let response = MoveFeedBackwardResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_backward_decode_length_too_long() {
    let response =
        MoveFeedBackwardResponse::from_packet(&response_packet(17, &[0x00, 0x00, 0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn move_feed_forward_create_command() {
    let packet = MoveFeedForward::new(29, 20).to_packet().unwrap();
    assert_eq!(29, packet.to_address);
    assert_eq!(2, packet.payload_length);
    assert_eq!(vec![0x04, 0x14], packet.payload);
}

#[test]
fn move_feed_forward_decode_ok() {
    let response = MoveFeedForwardResponse::from_packet(&response_packet(23, &[0x00, 0x01, 0x02]));
    assert_eq!(0, response.to_address);
    assert_eq!(23, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(258, response.expected_time_to_feed);
}

#[test]
fn move_feed_forward_decode_uninitialized_feeder() {
    let response = MoveFeedForwardResponse::from_packet(&response_packet(39, &[0x03, 0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::UninitializedFeeder), response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_forward_decode_motor_fault() {
    let response = MoveFeedForwardResponse::from_packet(&response_packet(39, &[0x02, 0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::CouldNotReach), response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_forward_accepts_short_error_only_payload() {
    let response = MoveFeedForwardResponse::from_packet(&response_packet(39, &[]));
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(0, response.expected_time_to_feed);
    let response = MoveFeedForwardResponse::from_packet(&response_packet(39, &[0x04]));
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::FeedingInProgress), response.error);
    assert_eq!(0, response.expected_time_to_feed);
}

#[test]
fn move_feed_status_create_command() {
    let packet = MoveFeedStatus::new(29).to_packet().unwrap();
    assert_eq!(29, packet.to_address);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0x06], packet.payload);
}

#[test]
fn move_feed_status_decode_ok() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(23, &[0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(23, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
}

#[test]
fn move_feed_status_decode_uninitialized_feeder() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(39, &[0x03]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::UninitializedFeeder), response.error);
}

#[test]
fn move_feed_status_decode_could_not_reach() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(39, &[0x02]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::CouldNotReach), response.error);
}

#[test]
fn move_feed_status_decode_feeding_in_progress() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(39, &[0x04]));
    assert_eq!(0, response.to_address);
    assert_eq!(39, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::FeedingInProgress), response.error);
}

#[test]
fn move_feed_status_decode_length_too_short() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(17, &[]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn move_feed_status_decode_length_too_long() {
    let response = MoveFeedStatusResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn program_feeder_floor_address_create_command() {
    let packet = ProgramFeederFloorAddress::new(UUID, 93)
        .to_packet()
        .unwrap();
    assert_eq!(0xFF, packet.to_address);
    assert_eq!(14, packet.payload_length);
    let mut expected = vec![0xC2];
    expected.extend_from_slice(&UUID_BYTES);
    expected.push(93);
    assert_eq!(expected, packet.payload);
}

#[test]
fn program_feeder_floor_address_decode_ok() {
    let response = ProgramFeederFloorAddressResponse::from_packet(&response_packet(24, &[0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(24, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
}

#[test]
fn program_feeder_floor_address_decode_length_too_short() {
    let response = ProgramFeederFloorAddressResponse::from_packet(&response_packet(17, &[]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn program_feeder_floor_address_decode_length_too_long() {
    let response =
        ProgramFeederFloorAddressResponse::from_packet(&response_packet(17, &[0x00, 0x00]));
    assert_eq!(0, response.to_address);
    assert_eq!(17, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
}

#[test]
fn uninitialized_feeders_respond_create_command() {
    let packet = UninitializedFeedersRespond::new().to_packet().unwrap();
    assert_eq!(0xFF, packet.to_address);
    assert_eq!(1, packet.payload_length);
    assert_eq!(vec![0xC3], packet.payload);
}

#[test]
fn uninitialized_feeders_respond_decode_ok() {
    // From address is zero because the feeder floor may not be programmed.
    let response =
        UninitializedFeedersRespondResponse::from_packet(&response_packet(0, &uuid_payload(0x00)));
    assert_eq!(0, response.to_address);
    assert_eq!(0, response.from_address);
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(Some(UUID.to_owned()), response.uuid);
}

#[test]
fn uninitialized_feeders_respond_decode_length_too_short() {
    let mut payload = uuid_payload(0x00);
    payload.pop();
    let response = UninitializedFeedersRespondResponse::from_packet(&response_packet(0, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(0, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn uninitialized_feeders_respond_decode_length_too_long() {
    let mut payload = uuid_payload(0x00);
    payload.push(0xFF);
    let response = UninitializedFeedersRespondResponse::from_packet(&response_packet(0, &payload));
    assert_eq!(0, response.to_address);
    assert_eq!(0, response.from_address);
    assert!(!response.valid);
    assert_eq!(None, response.error);
    assert_eq!(None, response.uuid);
}

#[test]
fn command_send_returns_none_on_timeout() {
    let mut bus = TestBus::new();
    let command = GetVersion::new(7);
    bus.when(&command).timeout();
    assert_eq!(None, command.send(&mut bus).unwrap());
}

#[test]
fn command_send_decodes_response() {
    let mut bus = TestBus::new();
    let command = GetVersion::new(7);
    bus.when(&command).reply(response_packet(7, &[0x00]));
    let response = command.send(&mut bus).unwrap().expect("response");
    assert!(response.valid);
    assert_eq!(Some(ErrorTypes::None), response.error);
    assert_eq!(7, response.from_address);
}
