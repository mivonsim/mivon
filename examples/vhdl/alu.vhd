-- Arithmetic test bench for mivon-vhdl
-- Addition, subtraction, multiplication
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity alu is
  generic (
    WIDTH : integer := 8
  );
  port (
    clk   : in  std_logic;
    rst   : in  std_logic;
    a     : in  std_logic_vector(WIDTH-1 downto 0);
    b     : in  std_logic_vector(WIDTH-1 downto 0);
    op    : in  std_logic_vector(1 downto 0);
    result: out std_logic_vector(WIDTH-1 downto 0);
    carry : out std_logic
  );
end entity alu;

architecture rtl of alu is
  signal a_reg, b_reg : unsigned(WIDTH-1 downto 0);
  signal result_reg   : unsigned(WIDTH downto 0);
  signal op_reg       : std_logic_vector(1 downto 0);
begin
  p_alu : process (clk, rst) is
  begin
    if rst = '1' then
      a_reg <= (others => '0');
      b_reg <= (others => '0');
      op_reg <= "00";
      result_reg <= (others => '0');
    elsif rising_edge(clk) then
      a_reg <= unsigned(a);
      b_reg <= unsigned(b);
      op_reg <= op;
      case op_reg is
        when "00" =>
          result_reg <= resize(unsigned(a_reg), WIDTH+1) + resize(unsigned(b_reg), WIDTH+1);
        when "01" =>
          result_reg <= resize(unsigned(a_reg), WIDTH+1) - resize(unsigned(b_reg), WIDTH+1);
        when "10" =>
          result_reg <= unsigned(a_reg) * unsigned(b_reg);
        when others =>
          result_reg <= (others => '0');
      end case;
    end if;
  end process p_alu;

  result <= std_logic_vector(result_reg(WIDTH-1 downto 0));
  carry <= result_reg(WIDTH);
end architecture rtl;

-- Test bench
entity alu_tb is
end entity alu_tb;

architecture behavioral of alu_tb is
  component alu is
    generic (
      WIDTH : integer := 8
    );
    port (
      clk   : in  std_logic;
      rst   : in  std_logic;
      a     : in  std_logic_vector(WIDTH-1 downto 0);
      b     : in  std_logic_vector(WIDTH-1 downto 0);
      op    : in  std_logic_vector(1 downto 0);
      result: out std_logic_vector(WIDTH-1 downto 0);
      carry : out std_logic
    );
  end component;

  signal tb_clk : std_logic := '0';
  signal tb_rst : std_logic := '1';
  signal tb_a   : std_logic_vector(7 downto 0) := (others => '0');
  signal tb_b   : std_logic_vector(7 downto 0) := (others => '0');
  signal tb_op  : std_logic_vector(1 downto 0) := "00";
  signal tb_result : std_logic_vector(7 downto 0);
  signal tb_carry : std_logic;

begin
  u_dut : alu
    generic map (WIDTH => 8)
    port map (
      clk   => tb_clk,
      rst   => tb_rst,
      a     => tb_a,
      b     => tb_b,
      op    => tb_op,
      result=> tb_result,
      carry => tb_carry
    );

  p_clk : process is
  begin
    tb_clk <= '0';
    wait for 5 ns;
    tb_clk <= '1';
    wait for 5 ns;
  end process p_clk;

  p_stim : process is
    variable v_count : integer := 0;
  begin
    tb_rst <= '1';
    wait for 10 ns;
    tb_rst <= '0';
    wait for 10 ns;

    -- Test addition: 5 + 3 = 8
    tb_a <= "00000101";
    tb_b <= "00000011";
    tb_op <= "00";
    wait for 20 ns;

    -- Test subtraction: 10 - 4 = 6
    tb_a <= "00001010";
    tb_b <= "00000100";
    tb_op <= "01";
    wait for 20 ns;

    -- Test multiplication: 3 * 4 = 12
    tb_a <= "00000011";
    tb_b <= "00000100";
    tb_op <= "10";
    wait for 20 ns;

    v_count := v_count + 1;
    wait;
  end process p_stim;
end architecture behavioral;
