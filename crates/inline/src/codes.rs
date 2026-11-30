//! Inline XBRL error codes. The specification defines no standard codes; the local names
//! follow the conformance suite (`ix11.<section>:<Name>`), so a code's local part equals the
//! suite's expected error.

pub const UNSUPPORTED_DOCUMENT_TYPE: &str = "ix11.3.1:UnsupportedDocumentType";
pub const DUPLICATE_ID: &str = "ix11.3.2:DuplicateId";
pub const HEADER_ABSENT: &str = "ix11.8.1.3:HeaderAbsent";
pub const RESOURCES_ABSENT: &str = "ix11.14.1.2:ResourcesAbsent";
pub const REFERENCES_ABSENT: &str = "ix11.12.1.2:ReferencesAbsent";
pub const REPEATED_OTHER_ATTRIBUTES: &str = "ix11.12.1.2:RepeatedOtherAttributes";
pub const REPEATED_ID_ATTRIBUTE: &str = "ix11.12.1.2:RepeatedIdAttribute";
pub const REFERENCES_NAMESPACE_CLASH: &str = "ix11.12.1.2:ReferencesNamespaceClash";
pub const INVALID_ATTRIBUTE_CONTENT: &str = "ix11.3.3:InvalidAttributeContent";
pub const MISPLACED_IX_ELEMENT: &str = "ix11.14.1.2:MisplacedIXElement";
pub const MISPLACED_EXCLUDE: &str = "ix11.5.1.1:MisplacedExclude";
pub const DANGLING_CONTINUATION: &str = "ix11.4.1.2:DanglingContinuation";
pub const CONTINUATION_REUSE: &str = "ix11.4.1.2:ContinuationReuse";
pub const UNREFERENCED_CONTINUATION: &str = "ix11.4.1.2:UnreferencedContinuation";
pub const CONTINUATION_INVALID_NESTING: &str = "ix11.4.1.2:ContinuationInvalidNesting";
pub const UNKNOWN_CONTEXT: &str = "ix11.10.1.2:UnknownContext";
pub const UNKNOWN_UNIT: &str = "ix11.10.1.2:UnknownUnit";
pub const UNKNOWN_TUPLE: &str = "ix11.15.1.2:UnknownTuple";
pub const DUPLICATE_TUPLE_ID: &str = "ix11.15.1.2:DuplicateTupleId";
pub const ORDER_ABSENT: &str = "ix11.15.1.2:OrderAbsent";
pub const ORDER_DUPLICATE: &str = "ix11.15.1.2:OrderDuplicate";
pub const ORDER_ON_NON_TUPLE_CHILD: &str = "ix11.15.1.2:OrderOnNonTupleChild";
pub const INCONSISTENT_TARGETS: &str = "ix11.15.1.2:InconsistentTargets";
pub const TUPLE_CYCLE: &str = "ix11.15.1.2:TupleCycle";
pub const TUPLE_NON_EMPTY_VALIDATION: &str = "ix11.15.1.2:TupleNonEmptyValidation";
pub const NIL_TUPLE_WITH_CHILD: &str = "ix11.15.1.2:NilTupleWithChild";
pub const INVALID_TUPLE_CHILD: &str = "ix11.15.1.2:InvalidTupleChild";
pub const FOOTNOTE_WITHOUT_XML_LANG: &str = "ix11.6.1.2:FootnoteWithoutXmlLangInScope";
pub const RELATIONSHIP_CROSS_DUPLICATION: &str = "ix11.13.1.2:RelationshipCrossDuplication";
pub const RELATIONSHIP_MIXED_TO_REFS: &str = "ix11.13.1.2:RelationshipMixedToRefs";
pub const DANGLING_RELATIONSHIP_FROM_REF: &str = "ix11.13.1.2:DanglingRelationshipFromRef";
pub const DANGLING_RELATIONSHIP_TO_REF: &str = "ix11.13.1.2:DanglingRelationshipToRef";
pub const FORMAT_UNDEFINED: &str = "ix11.10.1.2:FormatUndefined";
pub const INVALID_DATA_TYPE: &str = "ix11.10.1.2:InvalidDataType";
pub const FORMAT_ABSENT_NEGATIVE_NUMBER: &str = "ix11.10.1.2:FormatAbsentNegativeNumber";
pub const PRECISION_AND_DECIMALS_PRESENT: &str = "ix11.10.1.2:PrecisionAndDecimalsPresent";
pub const PRECISION_AND_DECIMALS_ABSENT: &str = "ix11.10.1.2:PrecisionAndDecimalsAbsent";
pub const NON_FRACTION_CHILD_ELEMENT_MIXED: &str = "ix11.10.1.1:NonFractionChildElementMixed";
pub const NON_FRACTION_NESTED_NIL_MISMATCH: &str = "ix11.10.1.2:NonFractionNestedNilMismatch";
pub const NON_FRACTION_NESTED_ATTRIBUTE_MISMATCH: &str =
    "ix11.10.1.2:NonFractionNestedAttributeMismatch";
pub const NON_FRACTION_INCOMPLETE_CONTENT: &str = "ix11.10.1.1:NonFractionIncompleteContent";
pub const INCOMPLETE_FRACTION: &str = "ix11.7.1.2:IncompleteFraction";
pub const MULTIPLE_NUMERATOR_DENOMINATOR: &str = "ix11.7.1.2:MultipleNumeratorDenominator";
pub const UNKNOWN_FRACTION_CHILD: &str = "ix11.7.1.2:UnknownFractionChild";
pub const FRACTION_NESTED_NIL_MISMATCH: &str = "ix11.7.1.3:FractionNestedNilMismatch";
pub const FRACTION_NESTED_ATTRIBUTE_MISMATCH: &str = "ix11.7.1.3:FractionNestedAttributeMismatch";
pub const NON_FRACTION_NON_NUMERIC: &str = "ix11.10.1.2:NonFractionNonNumericConcept";
pub const FRACTION_NOT_FRACTION_TYPE: &str = "ix11.7.1.3:FractionNotFractionType";
