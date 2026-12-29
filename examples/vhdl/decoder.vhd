-- Decoder test bench for mivon-vhdl
-- 2-to-4 decoder with concurrent signal assignments
library ieee;
use ieee.std_logic_1164.all;

entity decoder2to4 is
  port (
    a   : in  std_logic;
    b   : in  std_logic;
    en  : in  std_logic;
    y0  : out std_logic;
    y1  : out std_logic;
    y2  : out std_logic;
    y3  : out std_logic
  );
end entity decoder2to4;

architecture dataflow of decoder2to4 is
begin
  y0 <= en and (not a) and (not b);
  y1 <= en and (not a) and b;
  y2 <= en and a and (not b);
  y3 <= en and a and b;
end architecture dataflow;

-- Test bench
entity decoder_tb is
end entity decoder_tb;

architecture behavioral of decoder_tb is
  component decoder2to4 is
    port (
      a   : in  std_logic;
      b   : in  std_logic;
      en  : in  std_logic;
      y0  : out std_logic;
      y1  : out std_logic;
      y2  : out std_logic;
      y3  : out std_logic
    );
  end component;

  signal tb_a   : std_logic := '0';
  signal tb_b   : std_logic := '0';
  signal tb_en  : std_logic := '0';
  signal tb_y0  : std_logic;
  signal tb_y1  : std_logic;
  signal tb_y2  : std_logic;
  signal tb_y3  : std_logic;

begin
  u_dut : decoder2to4
    port map (
      a   => tb_a,
      b   => tb_b,
      en  => tb_en,
      y0  => tb_y0,
      y1  => tb_y1,
      y2  => tb_y2,
      y3  => tb_y3
    );

  p_stim : process is
  begin
    tb_en <= '0';
    tb_a <= '0';
    tb_b <= '0';
    wait for 10 ns;
    tb_en <= '1';
    tb_a <= '0';
    tb_b <= '0';
    wait for 10 ns;
    tb_a <= '0';
    tb_b <= '1';
    wait for 10 ns;
    tb_a <= '1';
    tb_b <= '0';
    wait for 10 ns;
    tb_a <= '1';
    tb_b <= '1';
    wait for 10 ns;
    tb_en <= '0';
    wait;
  end process p_stim;
end architecture behavioral;
