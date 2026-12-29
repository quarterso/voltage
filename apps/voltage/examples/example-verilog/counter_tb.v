`timescale 1ns/1ps
module counter_tb;
  reg clk = 0, rst = 1; wire [3:0] q;
  counter dut(clk, rst, q);
  always #5 clk = ~clk;
  initial begin
    #12 rst = 0; #50;
    if (q !== 5) $error("q is %0d", q); else $display("PASS");
    $finish;
  end
endmodule
