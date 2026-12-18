//! Mensagens arbitrárias do pipe do `ida-broker`: erro ou mensagem que se
//! recodifica igual, nunca pânico.
#![no_main]

use ida_broker::protocol::{ToBroker, ToCore};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = ToBroker::decode(data) {
        assert_eq!(ToBroker::decode(&m.encode()), Ok(m));
    }
    if let Ok(m) = ToCore::decode(data) {
        assert_eq!(ToCore::decode(&m.encode()), Ok(m));
    }
});
