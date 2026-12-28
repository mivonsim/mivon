-- ============================================================================
-- Test Bench VHDL untuk mivon-vhdl e2e Stage 3
-- Melengkapi: entity, architecture, package, component, generate, process
-- ============================================================================
library ieee;
use ieee.std_logic_1164.all;

-- Package dengan tipe dan konstanta
package test_pkg is
  constant DATA_WIDTH : integer := 8;
  type state_t is (IDLE, ACTIVE, DONE);
end package;

package body test_pkg is
end package body;

-- Entity DUT (Device Under Test)
entity counter_dut is
  generic (
    WIDTH : integer := DATA_WIDTH
  );
  port (
    clk   : in  std_logic;
    rst   : in  std_logic;
    en    : in  std_logic;
    count : out std_logic_vector(WIDTH-1 downto 0);
    done  : out std_logic
  );
end entity counter_dut;

architecture rtl of counter_dut is
  signal cnt_reg : std_logic_vector(WIDTH-1 downto 0);
  signal cnt_next : std_logic_vector(WIDTH-1 downto 0);
  signal state : state_t;
  signal done_reg : std_logic;
begin
  -- Process utama dengan sensitivity list
  p_main : process (clk, rst) is
  begin
    if rst = '1' then
      cnt_reg <= (others => '0');
      state <= IDLE;
      done_reg <= '0';
    elsif rising_edge(clk) then
      if en = '1' then
        cnt_reg <= cnt_next;
        case state is
          when IDLE =>
            state <= ACTIVE;
          when ACTIVE =>
            state <= DONE;
            done_reg <= '1';
          when DONE =>
            state <= IDLE;
            done_reg <= '0';
        end case;
      end if;
    end if;
  end process p_main;

  -- Komputasi kombinatorial
  cnt_next <= cnt_reg + 1;
  count <= cnt_reg;
  done <= done_reg;
end architecture rtl;

-- Entity Test Bench
entity counter_tb is
end entity counter_tb;

architecture behavioral of counter_tb is
  -- Komponen DUT
  component counter_dut is
    generic (
      WIDTH : integer := 8
    );
    port (
      clk   : in  std_logic;
      rst   : in  std_logic;
      en    : in  std_logic;
      count : out std_logic_vector(7 downto 0);
      done  : out std_logic
    );
  end component;

  -- Sinyal test bench
  signal tb_clk : std_logic := '0';
  signal tb_rst : std_logic := '1';
  signal tb_en  : std_logic := '0';
  signal tb_count : std_logic_vector(7 downto 0);
  signal tb_done : std_logic;

  -- Generate instance dengan port map
  begin
    u_dut : counter_dut
      generic map (WIDTH => 8)
      port map (
        clk   => tb_clk,
        rst   => tb_rst,
        en    => tb_en,
        count => tb_count,
        done  => tb_done
      );

    -- Generate block untuk multiple instances (simplified)
    gen_check : for i in 0 to 3 generate
      signal check_reg : std_logic := '0';
    begin
      check_reg <= tb_done;
    end generate gen_check;

    -- Clock generation (simplified)
    process is
    begin
      tb_clk <= '0';
      wait for 5 ns;
      tb_clk <= '1';
      wait for 5 ns;
    end process;

    -- Stimulus
    process is
    begin
      tb_rst <= '1';
      tb_en <= '0';
      wait for 10 ns;
      tb_rst <= '0';
      wait for 10 ns;
      tb_en <= '1';
      wait for 50 ns;
      tb_en <= '0';
      wait;
    end process;
  end;
