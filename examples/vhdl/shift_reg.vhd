-- Shift register test bench for mivon-vhdl
library ieee;
use ieee.std_logic_1164.all;

entity shift_reg is
  generic (
    WIDTH : integer := 8
  );
  port (
    clk   : in  std_logic;
    rst   : in  std_logic;
    sin   : in  std_logic;
    sout  : out std_logic
  );
end entity shift_reg;

architecture rtl of shift_reg is
  signal reg : std_logic_vector(WIDTH-1 downto 0);
begin
  p_shift : process (clk, rst) is
  begin
    if rst = '1' then
      reg <= (others => '0');
    elsif rising_edge(clk) then
      reg <= sin & reg(WIDTH-1 downto 1);
    end if;
  end process p_shift;

  sout <= reg(0);
end architecture rtl;

-- Test bench
entity shift_reg_tb is
end entity shift_reg_tb;

architecture behavioral of shift_reg_tb is
  component shift_reg is
    generic (
      WIDTH : integer := 8
    );
    port (
      clk   : in  std_logic;
      rst   : in  std_logic;
      sin   : in  std_logic;
      sout  : out std_logic
    );
  end component;

  signal tb_clk : std_logic := '0';
  signal tb_rst : std_logic := '1';
  signal tb_sin : std_logic := '0';
  signal tb_sout : std_logic;

begin
  u_dut : shift_reg
    generic map (WIDTH => 8)
    port map (
      clk   => tb_clk,
      rst   => tb_rst,
      sin   => tb_sin,
      sout  => tb_sout
    );

  p_clk : process is
  begin
    tb_clk <= '0';
    wait for 5 ns;
    tb_clk <= '1';
    wait for 5 ns;
  end process p_clk;

  p_stim : process is
  begin
    tb_rst <= '1';
    wait for 10 ns;
    tb_rst <= '0';
    tb_sin <= '1';
    wait for 20 ns;
    tb_sin <= '0';
    wait for 40 ns;
    wait;
  end process p_stim;
end architecture behavioral;
