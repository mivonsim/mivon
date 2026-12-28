-- Test VHDL file for mivon-vhdl e2e stage 1
-- Simple entity with port and generic
library ieee;
use ieee.std_logic_1164.all;

entity counter is
  generic (
    WIDTH : integer := 8
  );
  port (
    clk   : in  std_logic;
    rst   : in  std_logic;
    en    : in  std_logic;
    count : out std_logic_vector(WIDTH-1 downto 0)
  );
end entity counter;

architecture rtl of counter is
  signal cnt_reg : std_logic_vector(WIDTH-1 downto 0);
  signal cnt_next : std_logic_vector(WIDTH-1 downto 0);
begin
  p_counter : process (clk, rst) is
  begin
    if rst = '1' then
      cnt_reg <= (others => '0');
    elsif rising_edge(clk) then
      if en = '1' then
        cnt_reg <= cnt_next;
      end if;
    end if;
  end process p_counter;

  cnt_next <= cnt_reg + 1;
  count <= cnt_reg;
end architecture rtl;
