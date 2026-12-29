-- FSM test bench for mivon-vhdl
-- Finite state machine with case statement
library ieee;
use ieee.std_logic_1164.all;

entity fsm_controller is
  port (
    clk   : in  std_logic;
    rst   : in  std_logic;
    start : in  std_logic;
    done  : out std_logic;
    state : out std_logic_vector(1 downto 0)
  );
end entity fsm_controller;

architecture rtl of fsm_controller is
  type state_t is (IDLE, PROCESS, FINISH);
  signal curr_state, next_state : state_t;
begin
  p_state_reg : process (clk, rst) is
  begin
    if rst = '1' then
      curr_state <= IDLE;
    elsif rising_edge(clk) then
      curr_state <= next_state;
    end if;
  end process p_state_reg;

  p_next_state : process (curr_state, start) is
  begin
    case curr_state is
      when IDLE =>
        if start = '1' then
          next_state <= PROCESS;
        else
          next_state <= IDLE;
        end if;
      when PROCESS =>
        next_state <= FINISH;
      when FINISH =>
        next_state <= IDLE;
    end case;
  end process p_next_state;

  p_outputs : process (curr_state) is
  begin
    case curr_state is
      when IDLE =>
        done <= '0';
        state <= "00";
      when PROCESS =>
        done <= '0';
        state <= "01";
      when FINISH =>
        done <= '1';
        state <= "10";
    end case;
  end process p_outputs;
end architecture rtl;
