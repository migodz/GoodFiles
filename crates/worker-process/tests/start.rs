//! The real program starts with either profile and answers.

use gf_contracts::ErrorCode;
use gf_runtime::CancelToken;
use gf_worker::{Call, Failure, Profile, Workers};

enum Unknown {}
impl Call for Unknown {
    const NAME: &'static str = "test.unknown";
    type Params = ();
    type Result = ();
}

#[test]
fn the_program_answers() {
    for profile in [Profile::Files, Profile::Extensions] {
        let workers =
            Workers::new(profile, 1).program(env!("CARGO_BIN_EXE_goodfiles-worker").into());
        let answer = workers.call::<Unknown>(&(), &CancelToken::new());
        let Err(Failure::Refused(error)) = answer else {
            panic!("{profile:?}: {answer:?}");
        };
        assert_eq!(error.code, ErrorCode::UnknownCommand);
    }
}
