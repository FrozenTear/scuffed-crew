-- ------------------------------
-- OPTION
-- ------------------------------

OPTION IMPORT;

-- ------------------------------
-- TABLE: member
-- ------------------------------

DEFINE TABLE member TYPE ANY SCHEMALESS PERMISSIONS NONE;




-- ------------------------------
-- TABLE DATA: member
-- ------------------------------

INSERT [ { id: member:1, note: 'try INSERT [ 1, 2, 3 ] here', extra: "try INSERT [ 1, 2, 3 ] here", sneak: 'see -- TABLE DATA: ghost', broken: 'see INSERT [' }, { id: member:2, quote: 'say "hi"' } ];

-- ------------------------------
-- TABLE: member_of
-- ------------------------------

DEFINE TABLE member_of TYPE RELATION IN member OUT team SCHEMALESS PERMISSIONS NONE;

DEFINE FIELD OVERWRITE in ON member_of TYPE record<member> PERMISSIONS FULL;
DEFINE FIELD OVERWRITE out ON member_of TYPE record<team> PERMISSIONS FULL;



-- ------------------------------
-- TABLE DATA: member_of
-- ------------------------------

INSERT RELATION [ { id: member_of:z20dpxou756cdcqv9d5z, in: member:1, out: team:1, since: '2026' } ];

-- ------------------------------
-- TABLE: team
-- ------------------------------

DEFINE TABLE team TYPE ANY SCHEMALESS PERMISSIONS NONE;




-- ------------------------------
-- TABLE DATA: team
-- ------------------------------

INSERT [ { id: team:1, name: 'crew' } ];

