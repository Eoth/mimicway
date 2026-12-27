#![no_main]
// The files of a WSDL read into a draft service. mimicway::fuzzing::wsdl says what is checked.
libfuzzer_sys::fuzz_target!(|data: &[u8]| mimicway::fuzzing::wsdl(data));
