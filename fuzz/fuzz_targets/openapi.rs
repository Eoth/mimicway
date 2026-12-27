#![no_main]
// An OpenAPI or Swagger document read into a draft service. mimicway::fuzzing::openapi says what is checked.
libfuzzer_sys::fuzz_target!(|data: &[u8]| mimicway::fuzzing::openapi(data));
