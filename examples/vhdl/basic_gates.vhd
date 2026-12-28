-- Test VHDL file for mivon-vhdl e2e stage 1
-- Entity with multiple ports and components
library ieee;
use ieee.std_logic_1164.all;

entity and_gate is
  port (
    a : in  std_logic;
    b : in  std_logic;
    y : out std_logic
  );
end entity and_gate;

architecture dataflow of and_gate is
begin
  y <= a and b;
end architecture dataflow;

entity mux2 is
  port (
    sel : in  std_logic;
    in0 : in  std_logic;
    in1 : in  std_logic;
    out : out std_logic
  );
end entity mux2;

architecture rtl of mux2 is
begin
  process (sel, in0, in1) is
  begin
    if sel = '0' then
      out <= in0;
    else
      out <= in1;
    end if;
  end process;
end architecture rtl;
