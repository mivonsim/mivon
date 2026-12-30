use super::*;
use vhdl_extract::*;

    #[test]
    fn scan_entity_and_architecture() {
        let src = "\
entity my_ent is
  port (a : in bit; b : out bit);
end my_ent;

architecture rtl of my_ent is
begin
  b <= a;
end rtl;
";
        let s = scan(src).unwrap();
        assert_eq!(
            s.entities,
            vec![VhdlEntity {
                name: "my_ent".to_string(),
                line: 1,
                generics: vec![],
                ports: vec![
                    VhdlPort {
                        name: "a".to_string(),
                        mode: "in".to_string(),
                        type_name: "bit".to_string(),
                    },
                    VhdlPort {
                        name: "b".to_string(),
                        mode: "out".to_string(),
                        type_name: "bit".to_string(),
                    },
                ]
            }]
        );
        assert_eq!(
            s.architectures,
            vec![VhdlArchitecture {
                name: "rtl".to_string(),
                entity: "my_ent".to_string(),
                line: 5,
                signals: vec![],
                components: vec![],
                processes: vec![]
            }]
        );
    }

    #[test]
    fn scan_case_insensitive_keywords() {
        let src = "ENTITY FOO IS END FOO;";
        let s = scan(src).unwrap();
        assert_eq!(
            s.entities,
            vec![VhdlEntity {
                name: "FOO".to_string(),
                line: 1,
                generics: vec![],
                ports: vec![]
            }]
        );
    }

    #[test]
    fn scan_skips_line_comments() {
        // Entitas di dalam komentar `--` tidak boleh dikenali.
        let src = "-- entity ghost is end ghost;\nentity real is end real;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.entities[0].name, "real");
    }

    #[test]
    fn scan_unterminated_entity_errors() {
        let r = scan("entity dangling is\n");
        assert!(matches!(r, Err(VhdlScanError::Unterminated { .. })));
    }

    #[test]
    fn scan_two_entities_two_architectures() {
        let src = "\
entity a is end a;
entity b is end b;
architecture xa of a is end xa;
architecture xb of b is end xb;
";
        let s = scan(src).unwrap();
        assert_eq!(s.entities.len(), 2);
        assert_eq!(s.architectures.len(), 2);
        assert_eq!(s.architectures[0].entity, "a");
        assert_eq!(s.architectures[1].entity, "b");
    }

    #[test]
    fn scan_ports_multiple_names_and_vector_type() {
        let src = "\
entity my_ent is
  port (
    clk : in bit;
    a, b : out std_logic_vector(7 downto 0);
    en : inout bit
  );
end my_ent;
";
        let s = scan(src).unwrap();
        assert_eq!(s.entities.len(), 1);
        let ports = &s.entities[0].ports;
        // clk, a, b, en -> 4 port.
        assert_eq!(ports.len(), 4, "4 port dikenali: {ports:?}");
        assert_eq!(ports[0].name, "clk");
        assert_eq!(ports[0].mode, "in");
        assert_eq!(ports[0].type_name, "bit");
        // a dan b berbagi mode/out dan tipe vektor.
        assert_eq!(ports[1].name, "a");
        assert_eq!(ports[1].mode, "out");
        assert_eq!(ports[1].type_name, "std_logic_vector(7");
        assert_eq!(ports[2].name, "b");
        assert_eq!(ports[3].name, "en");
        assert_eq!(ports[3].mode, "inout");
    }

    #[test]
    fn extract_ports_no_port_clause_is_empty() {
        // Entitas tanpa klausa port -> ports kosong.
        let body = "is signal x : bit; end";
        assert!(extract_ports(body).is_empty());
    }

    #[test]
    fn extract_ports_skips_comments() {
        // Port di dalam komentar `--` tidak diambil.
        let body = "is port (a : in bit); -- b : out bit end";
        let ports = extract_ports(body);
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].name, "a");
    }

    #[test]
    fn scan_entity_generic_and_ports() {
        // Entity dengan klausa generic (sebelum port) — keduanya dikenali.
        let src = "\
entity my_ent is
  generic (
    g : integer := 32;
    w : positive
  );
  port (
    clk : in bit;
    d : out std_logic_vector(7 downto 0)
  );
end my_ent;
";
        let s = scan(src).unwrap();
        assert_eq!(s.entities.len(), 1);
        let e = &s.entities[0];
        // Generic: g (integer), w (positive).
        assert_eq!(e.generics.len(), 2, "2 generic dikenali: {e:?}");
        assert_eq!(e.generics[0].name, "g");
        assert_eq!(e.generics[0].type_name, "integer");
        assert_eq!(e.generics[1].name, "w");
        assert_eq!(e.generics[1].type_name, "positive");
        // Port tetap diekstrak walau ada generic di atasnya.
        assert_eq!(e.ports.len(), 2);
        assert_eq!(e.ports[0].name, "clk");
        assert_eq!(e.ports[1].name, "d");
    }

    #[test]
    fn extract_generics_no_generic_is_empty() {
        // Body tanpa klausa generic -> kosong.
        let body = "is port (a : in bit); end";
        assert!(extract_generics(body).is_empty());
    }

    #[test]
    fn extract_generics_multiple_names_and_default() {
        // Nama ganda (dipisah koma) + default := diabaikan.
        let body = "is generic (a, b : integer := 8; c : positive); end";
        let gens = extract_generics(body);
        assert_eq!(gens.len(), 3, "a, b, c -> 3 generic: {gens:?}");
        assert_eq!(gens[0].name, "a");
        assert_eq!(gens[1].name, "b");
        assert_eq!(gens[2].name, "c");
        assert_eq!(gens[0].type_name, "integer");
        assert_eq!(gens[2].type_name, "positive");
    }

    #[test]
    fn scan_architecture_extracts_signals() {
        // Sinyal di body arsitektur (sebelum begin) diekstrak.
        let src = "\
entity my_ent is
  port (clk : in bit);
end my_ent;

architecture rtl of my_ent is
  signal a : bit;
  signal b, c : std_logic_vector(7 downto 0);
begin
  b <= a;
end rtl;
";
        let s = scan(src).unwrap();
        assert_eq!(s.architectures.len(), 1);
        let sigs = &s.architectures[0].signals;
        // a, b, c -> 3 sinyal.
        assert_eq!(sigs.len(), 3, "3 sinyal dikenali: {sigs:?}");
        assert_eq!(sigs[0].name, "a");
        assert_eq!(sigs[0].type_name, "bit");
        assert_eq!(sigs[1].name, "b");
        assert_eq!(sigs[1].type_name, "std_logic_vector(7");
        assert_eq!(sigs[2].name, "c");
        // Entitas tetap terdeteksi dengan 1 port.
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.entities[0].ports.len(), 1);
    }

    #[test]
    fn extract_signals_no_signal_is_empty() {
        // Body tanpa deklarasi signal -> kosong.
        let body = "is begin b <= a; end";
        assert!(extract_signals(body).is_empty());
    }

    #[test]
    fn scan_architecture_extracts_components() {
        // Komponen di body arsitektur diekstrak (nama + port).
        let src = "\
entity my_ent is
  port (clk : in bit);
end my_ent;

architecture rtl of my_ent is
  component and2 is
    port (a, b : in bit; y : out bit);
  end component;
  component dff is
    port (d, clk : in bit; q : out bit);
  end component;
begin
  u0 : and2 port map (a => x, b => y, y => z);
end rtl;
";
        let s = scan(src).unwrap();
        assert_eq!(s.architectures.len(), 1);
        let comps = &s.architectures[0].components;
        // and2, dff -> 2 komponen.
        assert_eq!(comps.len(), 2, "2 komponen dikenali: {comps:?}");
        assert_eq!(comps[0].name, "and2");
        assert_eq!(comps[0].ports.len(), 3); // a, b, y
        assert_eq!(comps[0].ports[2].name, "y");
        assert_eq!(comps[0].ports[2].mode, "out");
        assert_eq!(comps[1].name, "dff");
        assert_eq!(comps[1].ports.len(), 3); // d, clk, q
        assert!(s.architectures[0].signals.is_empty());
        assert_eq!(s.entities.len(), 1);
        assert_eq!(s.entities[0].ports.len(), 1);
    }

    #[test]
    fn extract_components_no_component_is_empty() {
        // Body tanpa deklarasi component -> kosong.
        let body = "is begin b <= a; end";
        assert!(extract_components(body, 1).is_empty());
    }

    #[test]
    fn scan_architecture_extracts_processes() {
        // Process di body arsitektur diekstrak (label + sensitivity).
        let src = "\
entity my_ent is
  port (clk : in bit);
end my_ent;

architecture rtl of my_ent is
  signal a : bit;
begin
  p0 : process (clk) is
  begin
    a <= '0';
  end process p0;
  p1 : process is
  begin
    a <= '1';
  end process p1;
end rtl;
";
        let s = scan(src).unwrap();
        assert_eq!(s.architectures.len(), 1);
        let procs = &s.architectures[0].processes;
        assert_eq!(procs.len(), 2, "2 process dikenali: {procs:?}");
        assert_eq!(procs[0].label.as_deref(), Some("p0"));
        assert_eq!(procs[0].sensitivity, vec!["clk".to_string()]);
        assert_eq!(procs[1].label.as_deref(), Some("p1"));
        // process tanpa `(` ... `)` -> sensitivity kosong.
        assert!(procs[1].sensitivity.is_empty());
        // Sinyal tetap diekstrak (a), entitas tetap 1 port.
        assert_eq!(s.architectures[0].signals.len(), 1);
        assert_eq!(s.entities[0].ports.len(), 1);
    }

    #[test]
    fn extract_processes_sensitivity_list() {
        // Sensitivity list multi-sinyal + `all` (tak dimasukkan).
        let body = "\
begin
  foo : process (clk, rst, en) is
  begin null; end process;
  bar : process (all) is
  begin null; end process;
end";
        let procs = extract_processes(body, 1);
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0].label.as_deref(), Some("foo"));
        assert_eq!(
            procs[0].sensitivity,
            vec!["clk".to_string(), "rst".to_string(), "en".to_string()]
        );
        assert_eq!(procs[1].label.as_deref(), Some("bar"));
        // `all` tak dimasukkan -> kosong.
        assert!(procs[1].sensitivity.is_empty());
    }

    #[test]
    fn scan_extracts_library_and_use_clauses() {
        // Klausa library/use tingkat file diekstrak.
        let src = "\
library ieee;
use ieee.std_logic_1164.all;
use work.my_pkg.all;

entity my_ent is
end my_ent;
";
        let s = scan(src).unwrap();
        assert_eq!(s.libraries, vec!["ieee".to_string()]);
        assert_eq!(
            s.uses,
            vec![
                "ieee.std_logic_1164.all".to_string(),
                "work.my_pkg.all".to_string()
            ]
        );
    }

    #[test]
    fn extract_clauses_substring_not_counted() {
        // Substring `use`/`library` di dalam kata lain tak terhitung.
        let src = "\
library ieee;
-- use ini komentar, diabaikan
reuse_this not_a_clause;
entity e is end e;
";
        let (libs, uses) = extract_clauses(src);
        assert_eq!(libs, vec!["ieee".to_string()]);
        // `reuse_this` (substring) dan komentar `-- use` tak terhitung.
        assert!(uses.is_empty());
    }

    #[test]
    fn scan_extracts_packages() {
        // Deklarasi `package` dan `package body` terdeteksi (nama + jenis).
        let src = "\
package my_pkg is
  type t is (a, b);
end package;

package body my_pkg is
  function f return integer is begin return 0; end;
end package body;

entity e is end e;
";
        let s = scan(src).unwrap();
        assert_eq!(s.packages.len(), 2);
        assert_eq!(s.packages[0].name, "my_pkg");
        assert_eq!(s.packages[0].kind, VhdlPackageKind::Decl);
        assert_eq!(s.packages[1].name, "my_pkg");
        assert_eq!(s.packages[1].kind, VhdlPackageKind::Body);
        // Entitas tetap terdeteksi (terpisah dari package).
        assert_eq!(s.entities.len(), 1);
    }

    #[test]
    fn scan_package_case_insensitive() {
        // Keyword `PACKAGE` (uppercase) tetap dikenali (case-insensitive).
        let src = "PACKAGE up is end PACKAGE;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.packages.len(), 1);
        assert_eq!(s.packages[0].name, "up");
        assert_eq!(s.packages[0].kind, VhdlPackageKind::Decl);
    }

    #[test]
    fn scan_extracts_subprograms() {
        // Subprogram `function`/`procedure` terdeteksi (nama + jenis).
        let src = "\
package p is
  function add return integer;
  procedure run;
end package;

function top_f return boolean is begin return true; end function;
";
        let s = scan(src).unwrap();
        // package p: function add + procedure run.
        // top-level: function top_f.
        assert_eq!(s.subprograms.len(), 3, "3 subprogram: {s:?}");
        assert_eq!(s.subprograms[0].name, "add");
        assert_eq!(s.subprograms[0].kind, VhdlSubprogramKind::Function);
        assert_eq!(s.subprograms[1].name, "run");
        assert_eq!(s.subprograms[1].kind, VhdlSubprogramKind::Procedure);
        assert_eq!(s.subprograms[2].name, "top_f");
        assert_eq!(s.subprograms[2].kind, VhdlSubprogramKind::Function);
        // `end function top_f` tidak doble-count (penutup di-skip).
        assert_eq!(s.packages.len(), 1);
    }

    #[test]
    fn scan_subprogram_end_not_double_counted() {
        // `end procedure p` (penutup) tidak dihitung sebagai subprogram.
        let src = "\
procedure p is begin null; end procedure p;
";
        let s = scan(src).unwrap();
        assert_eq!(s.subprograms.len(), 1);
        assert_eq!(s.subprograms[0].name, "p");
        assert_eq!(s.subprograms[0].kind, VhdlSubprogramKind::Procedure);
    }

    #[test]
    fn scan_extracts_type_declarations() {
        // `type`/`subtype` terdeteksi (nama + jenis benar).
        let src = "\
package p is
  type state_t is (idle, busy, done);
  type byte_t is array (7 downto 0) of bit;
  type reg_t is record f1 : bit; f2 : bit; end record;
  subtype small_int is integer range 0 to 7;
end package;
";
        let s = scan(src).unwrap();
        // state_t(Enum), byte_t(Other), reg_t(Record), small_int(Subtype).
        assert_eq!(s.type_decls.len(), 4, "4 tipe dikenali: {s:?}");
        assert_eq!(s.type_decls[0].name, "state_t");
        assert_eq!(s.type_decls[0].kind, VhdlTypeKind::Enum);
        assert_eq!(s.type_decls[1].name, "byte_t");
        assert_eq!(s.type_decls[1].kind, VhdlTypeKind::Other);
        assert_eq!(s.type_decls[2].name, "reg_t");
        assert_eq!(s.type_decls[2].kind, VhdlTypeKind::Record);
        assert_eq!(s.type_decls[3].name, "small_int");
        assert_eq!(s.type_decls[3].kind, VhdlTypeKind::Subtype);
        // Package tetap terdeteksi (1).
        assert_eq!(s.packages.len(), 1);
    }

    #[test]
    fn scan_type_end_not_double_counted() {
        // Penutup `end type`/`end subtype` tidak dihitung sebagai deklarasi.
        // Tanpa guard akan menjadi 4 (doble-count).
        let src = "\
type e is (a, b); end type e;
subtype s is integer range 0 to 3; end subtype s;
";
        let s = scan(src).unwrap();
        assert_eq!(s.type_decls.len(), 2, "1 type + 1 subtype: {s:?}");
        assert_eq!(s.type_decls[0].name, "e");
        assert_eq!(s.type_decls[0].kind, VhdlTypeKind::Enum);
        assert_eq!(s.type_decls[1].name, "s");
        assert_eq!(s.type_decls[1].kind, VhdlTypeKind::Subtype);
    }

    #[test]
    fn scan_extracts_constants() {
        // Deklarasi `constant` diekstrak (nama + tipe + nilai + baris).
        let src = "\
constant WIDTH : integer := 8;
constant RESET : bit := '0';
";
        let s = scan(src).unwrap();
        assert_eq!(
            s.constants,
            vec![
                VhdlConstant {
                    name: "WIDTH".to_string(),
                    type_name: "integer".to_string(),
                    value: "8".to_string(),
                    line: 1,
                },
                VhdlConstant {
                    name: "RESET".to_string(),
                    type_name: "bit".to_string(),
                    value: "0".to_string(),
                    line: 2,
                },
            ]
        );
    }

    #[test]
    fn scan_constant_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "CONSTANT WIDTH : INTEGER := 8;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.constants.len(), 1, "{s:?}");
        assert_eq!(s.constants[0].name, "WIDTH");
        assert_eq!(s.constants[0].type_name, "INTEGER");
        assert_eq!(s.constants[0].value, "8");
    }

    #[test]
    fn scan_extracts_aliases() {
        // Deklarasi `alias` diekstrak (nama + tipe + target + baris).
        let src = "\
alias data_out : std_logic_vector is internal_data;
alias clk_alias : bit is clk;
";
        let s = scan(src).unwrap();
        assert_eq!(
            s.aliases,
            vec![
                VhdlAlias {
                    name: "data_out".to_string(),
                    type_name: "std_logic_vector".to_string(),
                    target: "internal_data".to_string(),
                    line: 1,
                },
                VhdlAlias {
                    name: "clk_alias".to_string(),
                    type_name: "bit".to_string(),
                    target: "clk".to_string(),
                    line: 2,
                },
            ]
        );
    }

    #[test]
    fn scan_alias_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "ALIAS DATA : BIT IS SIG;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.aliases.len(), 1, "{s:?}");
        assert_eq!(s.aliases[0].name, "DATA");
        assert_eq!(s.aliases[0].type_name, "BIT");
        assert_eq!(s.aliases[0].target, "SIG");
    }

    #[test]
    fn scan_extracts_configurations() {
        // Deklarasi `configuration` diekstrak (nama + entitas + baris).
        let src = "\
configuration cfg1 of my_ent is
end configuration;
configuration cfg2 of other_ent is
end configuration cfg2;
";
        let s = scan(src).unwrap();
        assert_eq!(s.configurations.len(), 2, "{s:?}");
        assert_eq!(s.configurations[0].name, "cfg1");
        assert_eq!(s.configurations[0].entity, "my_ent");
        assert_eq!(s.configurations[0].line, 1);
        assert_eq!(s.configurations[1].name, "cfg2");
        assert_eq!(s.configurations[1].entity, "other_ent");
        assert_eq!(s.configurations[1].line, 3);
    }

    #[test]
    fn scan_configuration_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "CONFIGURATION C OF E IS END CONFIGURATION;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.configurations.len(), 1, "{s:?}");
        assert_eq!(s.configurations[0].name, "C");
        assert_eq!(s.configurations[0].entity, "E");
        assert_eq!(s.configurations[0].line, 1);
    }

    #[test]
    fn extract_configuration_no_configuration_is_empty() {
        // Source tanpa `configuration` -> kosong.
        assert!(extract_configuration("entity e is end e;").is_empty());
    }

    #[test]
    fn scan_extracts_variables() {
        // Deklarasi `variable` diekstrak (nama + tipe + nilai opsional + baris).
        let src = "\
variable cnt : integer := 0;
variable flag : bit;
variable idx : natural := 7;
";
        let s = scan(src).unwrap();
        assert_eq!(s.variables.len(), 3, "{s:?}");
        assert_eq!(s.variables[0].name, "cnt");
        assert_eq!(s.variables[0].type_name, "integer");
        assert_eq!(s.variables[0].value, "0");
        assert_eq!(s.variables[0].line, 1);
        assert_eq!(s.variables[1].name, "flag");
        assert_eq!(s.variables[1].type_name, "bit");
        assert!(s.variables[1].value.is_empty());
        assert_eq!(s.variables[1].line, 2);
        assert_eq!(s.variables[2].name, "idx");
        assert_eq!(s.variables[2].type_name, "natural");
        assert_eq!(s.variables[2].value, "7");
        assert_eq!(s.variables[2].line, 3);
    }

    #[test]
    fn scan_variable_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "VARIABLE X : BOOLEAN := TRUE;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.variables.len(), 1, "{s:?}");
        assert_eq!(s.variables[0].name, "X");
        assert_eq!(s.variables[0].type_name, "BOOLEAN");
        assert_eq!(s.variables[0].value, "TRUE");
    }

    #[test]
    fn extract_variable_no_variable_is_empty() {
        // Source tanpa `variable` -> kosong.
        assert!(extract_variable("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_files() {
        // Deklarasi `file` diekstrak (nama + tipe file + path opsional + baris).
        let src = "\
file infile : text open read_mode is \"input.txt\";
file outfile : text;
file mem : ram_type is \"mem.dat\";
";
        let s = scan(src).unwrap();
        assert_eq!(s.files.len(), 3, "{s:?}");
        assert_eq!(s.files[0].name, "infile");
        assert_eq!(s.files[0].type_name, "text");
        // Path dalam string literal: tokenisasi potong di '.', ambil kata
        // pertama ("input" dari "input.txt").
        assert_eq!(s.files[0].path, "input");
        assert_eq!(s.files[0].line, 1);
        assert_eq!(s.files[1].name, "outfile");
        assert_eq!(s.files[1].type_name, "text");
        assert!(s.files[1].path.is_empty());
        assert_eq!(s.files[1].line, 2);
        assert_eq!(s.files[2].name, "mem");
        assert_eq!(s.files[2].type_name, "ram_type");
        assert_eq!(s.files[2].path, "mem");
        assert_eq!(s.files[2].line, 3);
    }

    #[test]
    fn scan_file_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "FILE F : INTEGER;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.files.len(), 1, "{s:?}");
        assert_eq!(s.files[0].name, "F");
        assert_eq!(s.files[0].type_name, "INTEGER");
    }

    #[test]
    fn extract_file_no_file_is_empty() {
        // Source tanpa `file` -> kosong.
        assert!(extract_file("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_attributes() {
        // Deklarasi `attribute` diekstrak (nama + tipe + baris).
        let src = "\
attribute keep : boolean;
attribute syn_preserve : boolean of ff : register;
attribute x : integer;
";
        let s = scan(src).unwrap();
        assert_eq!(s.attributes.len(), 3, "{s:?}");
        assert_eq!(s.attributes[0].name, "keep");
        assert_eq!(s.attributes[0].type_name, "boolean");
        assert_eq!(s.attributes[0].line, 1);
        assert_eq!(s.attributes[1].name, "syn_preserve");
        assert_eq!(s.attributes[1].type_name, "boolean");
        assert_eq!(s.attributes[1].line, 2);
        assert_eq!(s.attributes[2].name, "x");
        assert_eq!(s.attributes[2].type_name, "integer");
        assert_eq!(s.attributes[2].line, 3);
    }

    #[test]
    fn scan_attribute_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "ATTRIBUTE Y : STRING;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.attributes.len(), 1, "{s:?}");
        assert_eq!(s.attributes[0].name, "Y");
        assert_eq!(s.attributes[0].type_name, "STRING");
    }

    #[test]
    fn extract_attribute_no_attribute_is_empty() {
        // Source tanpa `attribute` -> kosong.
        assert!(extract_attribute("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_groups() {
        // Deklarasi `group template` diekstrak (nama + tipe grup + baris).
        let src = "\
group clk_grp : clock is (clk1, clk2);
group sig_grp : signal is (a, b);
group x : integer;
";
        let s = scan(src).unwrap();
        assert_eq!(s.groups.len(), 3, "{s:?}");
        assert_eq!(s.groups[0].name, "clk_grp");
        assert_eq!(s.groups[0].type_name, "clock");
        assert_eq!(s.groups[0].line, 1);
        assert_eq!(s.groups[1].name, "sig_grp");
        assert_eq!(s.groups[1].type_name, "signal");
        assert_eq!(s.groups[1].line, 2);
        assert_eq!(s.groups[2].name, "x");
        assert_eq!(s.groups[2].type_name, "integer");
        assert_eq!(s.groups[2].line, 3);
    }

    #[test]
    fn scan_group_case_insensitive() {
        // VHDL case-insensitive: keyword uppercase tetap dikenali.
        let src = "GROUP Y : BUS;\n";
        let s = scan(src).unwrap();
        assert_eq!(s.groups.len(), 1, "{s:?}");
        assert_eq!(s.groups[0].name, "Y");
        assert_eq!(s.groups[0].type_name, "BUS");
    }

    #[test]
    fn extract_group_no_group_is_empty() {
        // Source tanpa `group` -> kosong.
        assert!(extract_group("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_component_insts() {
        // Instanisasi komponen diekstrak (label + nama komponen + baris).
        let src = "\
u0 : and2 port map (a => x, b => y, y => z);
u1 : dff port map (d, clk, q);
u2 : buf port map (i, o);
";
        let s = scan(src).unwrap();
        assert_eq!(s.component_insts.len(), 3, "{s:?}");
        assert_eq!(s.component_insts[0].label, "u0");
        assert_eq!(s.component_insts[0].name, "and2");
        assert_eq!(s.component_insts[0].line, 1);
        assert_eq!(s.component_insts[1].label, "u1");
        assert_eq!(s.component_insts[1].name, "dff");
        assert_eq!(s.component_insts[1].line, 2);
        assert_eq!(s.component_insts[2].label, "u2");
        assert_eq!(s.component_insts[2].name, "buf");
        assert_eq!(s.component_insts[2].line, 3);
    }

    #[test]
    fn extract_component_inst_no_inst_is_empty() {
        // Source tanpa instansi komponen -> kosong.
        assert!(extract_component_inst("signal a : bit;").is_empty());
        assert!(extract_component_inst("entity e is end e;").is_empty());
    }

    #[test]
    fn scan_extracts_blocks() {
        // Blok diekstrak (label + baris).
        let src = "\
b1 : block is begin end block;
b2 : block (clk = '1') is begin end block b2;
";
        let s = scan(src).unwrap();
        assert_eq!(s.blocks.len(), 2, "{s:?}");
        assert_eq!(s.blocks[0].label, "b1");
        assert_eq!(s.blocks[0].line, 1);
        assert_eq!(s.blocks[1].label, "b2");
        assert_eq!(s.blocks[1].line, 2);
    }

    #[test]
    fn extract_block_no_block_is_empty() {
        // Source tanpa `block` -> kosong.
        assert!(extract_block("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_asserts() {
        // Pernyataan `assert` diekstrak (baris).
        let src = "\
assert x > 0 report \"x must be positive\" severity error;
signal a : bit;
assert y < 10 severity warning;
";
        let s = scan(src).unwrap();
        assert_eq!(s.asserts.len(), 2, "{s:?}");
        assert_eq!(s.asserts[0].line, 1);
        assert_eq!(s.asserts[1].line, 3);
    }

    #[test]
    fn extract_assert_no_assert_is_empty() {
        // Source tanpa `assert` -> kosong.
        assert!(extract_assert("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_reports() {
        // Pernyataan `report` diekstrak (baris).
        let src = "\
report \"startup\" severity note;
signal a : bit;
report \"done\" severity error;
";
        let s = scan(src).unwrap();
        assert_eq!(s.reports.len(), 2, "{s:?}");
        assert_eq!(s.reports[0].line, 1);
        assert_eq!(s.reports[1].line, 3);
    }

    #[test]
    fn extract_report_no_report_is_empty() {
        // Source tanpa `report` -> kosong.
        assert!(extract_report("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_waits() {
        // Pernyataan `wait` diekstrak (baris).
        let src = "\
wait;
signal a : bit;
wait until x = '1';
";
        let s = scan(src).unwrap();
        assert_eq!(s.waits.len(), 2, "{s:?}");
        assert_eq!(s.waits[0].line, 1);
        assert_eq!(s.waits[1].line, 3);
    }

    #[test]
    fn extract_wait_no_wait_is_empty() {
        // Source tanpa `wait` -> kosong.
        assert!(extract_wait("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_concurrent_assigns() {
        // Operator `<=` diekstrak (baris).
        let src = "\
a <= b;
c <= d and e;
f <= g;
";
        let s = scan(src).unwrap();
        assert_eq!(s.concurrent_assigns.len(), 3, "{s:?}");
        assert_eq!(s.concurrent_assigns[0].line, 1);
        assert_eq!(s.concurrent_assigns[1].line, 2);
        assert_eq!(s.concurrent_assigns[2].line, 3);
    }

    #[test]
    fn extract_concurrent_assign_no_assign_is_empty() {
        // Source tanpa `<=` -> kosong.
        assert!(extract_concurrent_assign("signal a : bit;").is_empty());
        assert!(extract_concurrent_assign("a + b;").is_empty());
    }

    #[test]
    fn scan_extracts_generates() {
        // Generate statement diekstrak (label + baris).
        let src = "\
g1 : generate
  a <= b;
end generate g1;

generate
  c <= d;
end generate;
";
        let s = scan(src).unwrap();
        assert_eq!(s.generates.len(), 2, "{s:?}");
        assert_eq!(s.generates[0].label.as_deref(), Some("g1"));
        assert_eq!(s.generates[0].line, 1);
        assert_eq!(s.generates[1].label, None);
        assert_eq!(s.generates[1].line, 5); // baris 4 kosong
    }

    #[test]
    fn extract_generate_no_generate_is_empty() {
        // Source tanpa `generate` -> kosong.
        assert!(extract_generate("signal a : bit;").is_empty());
    }

    #[test]
    fn scan_extracts_null_stmts() {
        // Pernyataan `null` diekstrak (baris).
        let src = "\
null;
signal a : bit;
null;
";
        let s = scan(src).unwrap();
        assert_eq!(s.null_stmts.len(), 2, "{s:?}");
        assert_eq!(s.null_stmts[0].line, 1);
        assert_eq!(s.null_stmts[1].line, 3);
    }

    #[test]
    fn extract_null_stmt_no_null_is_empty() {
        // Source tanpa `null;` -> kosong.
        assert!(extract_null_stmt("signal a : bit;").is_empty());
        assert!(extract_null_stmt("a <= b;").is_empty());
    }

    #[test]
    fn scan_extracts_if_stmts() {
        // Pernyataan `if` diekstrak (baris).
        let src = "\
if a = b then
  c <= d;
end if;
if e > f then
  g <= h;
end if;
";
        let s = scan(src).unwrap();
        assert_eq!(s.if_stmts.len(), 2, "{s:?}");
        assert_eq!(s.if_stmts[0].line, 1);
        assert_eq!(s.if_stmts[1].line, 4); // baris 3 adalah end if
    }

    #[test]
    fn extract_if_stmt_end_if_not_counted() {
        // `end if` tidak dihitung sebagai if.
        assert_eq!(extract_if_stmt("end if;").len(), 0);
        assert_eq!(extract_if_stmt("signal a : bit;").len(), 0);
    }

    #[test]
    fn scan_extracts_case_stmts() {
        // Pernyataan `case` diekstrak (baris).
        let src = "\
case a is
  when b => c <= d;
end case;
case e is
  when f => g <= h;
end case;
";
        let s = scan(src).unwrap();
        assert_eq!(s.case_stmts.len(), 2, "{s:?}");
        assert_eq!(s.case_stmts[0].line, 1);
        assert_eq!(s.case_stmts[1].line, 4); // baris 3 adalah end case
    }

    #[test]
    fn extract_case_stmt_end_case_not_counted() {
        // `end case` tidak dihitung sebagai case.
        assert_eq!(extract_case_stmt("end case;").len(), 0);
        assert_eq!(extract_case_stmt("signal a : bit;").len(), 0);
    }

    #[test]
    fn scan_extracts_loop_stmts() {
        // Pernyataan `loop` diekstrak (baris).
        let src = "\
loop
  a <= b;
end loop;
loop
  c <= d;
end loop;
";
        let s = scan(src).unwrap();
        assert_eq!(s.loop_stmts.len(), 2, "{s:?}");
        assert_eq!(s.loop_stmts[0].line, 1);
        assert_eq!(s.loop_stmts[1].line, 4); // baris 3 adalah end loop
    }

    #[test]
    fn extract_loop_stmt_end_loop_not_counted() {
        // `end loop` tidak dihitung sebagai loop.
        assert_eq!(extract_loop_stmt("end loop;").len(), 0);
        assert_eq!(extract_loop_stmt("signal a : bit;").len(), 0);
    }

    #[test]
    fn scan_extracts_exit_stmts() {
        // Pernyataan `exit`/`next` diekstrak (baris).
        let src = "\
exit;
next when condition;
exit loop1;
";
        let s = scan(src).unwrap();
        assert_eq!(s.exit_stmts.len(), 3, "{s:?}");
        assert_eq!(s.exit_stmts[0].line, 1);
        assert_eq!(s.exit_stmts[1].line, 2);
        assert_eq!(s.exit_stmts[2].line, 3);
    }

    #[test]
    fn extract_exit_stmt_not_counted_other() {
        // Keyword bukan exit/next tidak dihitung.
        assert_eq!(extract_exit_stmt("signal a : bit;").len(), 0);
        assert_eq!(extract_exit_stmt("loop ... end loop;").len(), 0);
    }

    #[test]
    fn scan_extracts_return_stmts() {
        // Pernyataan `return` diekstrak (baris).
        let src = "\
return;
return a + b;
return 42;
";
        let s = scan(src).unwrap();
        assert_eq!(s.return_stmts.len(), 3, "{s:?}");
        assert_eq!(s.return_stmts[0].line, 1);
        assert_eq!(s.return_stmts[1].line, 2);
        assert_eq!(s.return_stmts[2].line, 3);
    }

    #[test]
    fn extract_return_stmt_not_counted_other() {
        // Keyword bukan return tidak dihitung.
        assert_eq!(extract_return_stmt("signal a : bit;").len(), 0);
        assert_eq!(extract_return_stmt("returnx;").len(), 0);
    }

    #[test]
    fn scan_extracts_variable_assigns() {
        // Operator `:=` diekstrak (baris).
        let src = "\
a := b;
c := d + e;
f := g;
";
        let s = scan(src).unwrap();
        assert_eq!(s.variable_assigns.len(), 3, "{s:?}");
        assert_eq!(s.variable_assigns[0].line, 1);
        assert_eq!(s.variable_assigns[1].line, 2);
        assert_eq!(s.variable_assigns[2].line, 3);
    }

    #[test]
    fn extract_variable_assign_not_counted_other() {
        // Operator `:=` tidak ada -> kosong.
        assert!(extract_variable_assign("signal a : bit;").is_empty());
        assert!(extract_variable_assign("a <= b;").is_empty());
    }

    #[test]
    fn extract_component_inst_none() {
        // Tidak boleh panic; input tanpa instansi komponen -> kosong.
        assert!(extract_component_inst("signal a : bit;").is_empty());
        assert!(extract_component_inst("").is_empty());
    }

    #[test]
    fn extract_assert_basic() {
        let src = "assert x = 1 report \"bad\" severity error;";
        let asrts = extract_assert(src);
        assert_eq!(asrts.len(), 1);
        assert_eq!(asrts[0].line, 1);
    }

    #[test]
    fn extract_assert_none() {
        assert!(extract_assert("signal a : bit;").is_empty());
    }

    #[test]
    fn extract_wait_basic() {
        let src = "wait until clk = '1';";
        let waits = extract_wait(src);
        assert_eq!(waits.len(), 1);
        assert_eq!(waits[0].line, 1);
    }

    #[test]
    fn extract_wait_none() {
        assert!(extract_wait("signal a : bit;").is_empty());
    }

    #[test]
    fn extract_concurrent_assign_basic() {
        let src = "y <= a and b;";
        let assigns = extract_concurrent_assign(src);
        assert_eq!(assigns.len(), 1);
        assert_eq!(assigns[0].line, 1);
    }

    #[test]
    fn extract_concurrent_assign_none() {
        assert!(extract_concurrent_assign("signal a : bit;").is_empty());
    }
