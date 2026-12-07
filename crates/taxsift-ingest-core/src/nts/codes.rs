//! 상세·검색 응답의 코드에 붙이는 이름. 원천이 이름을 주지 않는 코드만 다룬다(output-contract.md 4절).
//!
//! 결정구분(19375)과 심급구분(19374)은 공개 상세 화면이 쓰는 공통코드표를 2026-11-21에 실측한 값이다
//! (`source-samples/codes-19375`, `codes-19374`). 생산기관은 공개 경로에 코드표가 없어, 실측 문서로 이름을
//! 확인한 코드만 둔다. 표에 없는 코드는 이름 없이(`None`) 코드만 내보낸다.

use crate::model::CodeName;

/// 결정구분(`ntstDcmDcsClCd`, 공통코드 19375).
const DECISION_TYPES: [(&str, &str); 23] = [
    ("01", "각하"),
    ("02", "채택"),
    ("03", "불채택"),
    ("04", "일부채택"),
    ("05", "기각"),
    ("06", "경정"),
    ("07", "인용"),
    ("08", "일부인용"),
    ("09", "재조사"),
    ("10", "국승"),
    ("11", "국패"),
    ("12", "일부국패"),
    ("13", "일부국승"),
    ("14", "합헌"),
    ("15", "위헌"),
    ("16", "헌법불합치"),
    ("19", "수범"),
    ("20", "지적"),
    ("22", "유죄"),
    ("23", "일부유죄"),
    ("24", "무죄"),
    ("99", "기타"),
    ("ZZ", "해당없음"),
];

/// 심급구분(`ntstDcmIntcClCd`, 공통코드 19374).
const INSTANCES: [(&str, &str); 11] = [
    ("01", "적부"),
    ("02", "이의"),
    ("03", "심사"),
    ("04", "심판"),
    ("05", "1심"),
    ("06", "2심"),
    ("07", "3심"),
    ("08", "4심"),
    ("09", "5심"),
    ("10", "6심"),
    ("ZZ", "해당없음"),
];

/// 생산기관(`ntstDcmSrcsOrgnClCd`, 검색의 `NTST_DCM_SRCS_ORGN_CL_CD`). 국세법령문서출처기관구분코드
/// (공통코드 19425, `source-samples/codes-19425`, 2026-12-07 실측) 전체다.
const PRODUCING_ORGS: [(&str, &str); 13] = [
    ("01", "국세청"),
    ("02", "기획재정부"),
    ("03", "법제처"),
    ("04", "조세심판원"),
    ("05", "감사원"),
    ("06", "재정경제부"),
    ("51", "지방법원"),
    ("52", "행정법원"),
    ("53", "고등법원"),
    ("54", "대법원"),
    ("55", "헌법재판소"),
    ("99", "기타"),
    ("ZZ", "해당없음"),
];

fn find(table: &[(&str, &'static str)], code: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, name)| *name)
}

/// 결정구분 코드의 이름(예: `05` 기각, `10` 국승). 표에 없으면 `None`.
pub fn decision_type_name(code: &str) -> Option<&'static str> {
    find(&DECISION_TYPES, code)
}

/// 심급구분 코드의 이름(예: `05` 1심). 표에 없으면 `None`.
pub fn instance_name(code: &str) -> Option<&'static str> {
    find(&INSTANCES, code)
}

pub(super) fn instance(code: String) -> CodeName {
    let name = instance_name(&code).map(str::to_string);
    CodeName { code, name }
}

pub(super) fn producing_org(code: String) -> CodeName {
    let name = find(&PRODUCING_ORGS, &code).map(str::to_string);
    CodeName { code, name }
}
