-- Test VHDL file for mivon-vhdl e2e stage 1
-- Package, component instantiation, generate
library ieee;
use ieee.std_logic_1164.all;

package my_pkg is
  constant WIDTH : integer := 16;
  type state_t is (IDLE, BUSY, DONE);
end package;

package body my_pkg is
end package body;

entity system is
  port (
    clk : in  std_logic;
    rst : in  std_logic;
    a   : in  std_logic_vector(WIDTH-1 downto 0);
    b   : in  std_logic_vector(WIDTH-1 downto 0);
    y   : out std_logic_vector(WIDTH-1 downto 0)
  );
end entity system;

architecture structural of system is
  component and_gate is
    port (
      a : in  std_logic;
      b : in  std_logic;
      y : out std_logic
    );
  end component;

  signal temp : std_logic_vector(WIDTH-1 downto 0);
begin
  gen_and : for i in 0 to WIDTH-1 generate
    u_and : and_gate port map (a => a(i), b => b(i), y => temp(i));
  end generate gen_and;

  y <= temp;
end architecture structural;
