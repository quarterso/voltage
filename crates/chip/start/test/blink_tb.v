`timescale 1ns / 1ps
// Does the light change after exactly TICKS ticks?
module blink_tb;
    reg  clk = 0;
    reg  rst = 1;
    wire led;
    integer errors = 0;

    blink #(.TICKS(5)) dut (.clk(clk), .rst(rst), .led(led));

    always #5 clk = ~clk;

    task expect_led(input want);
        if (led !== want) begin
            errors = errors + 1;
            $error("led is %b, expected %b", led, want);
        end
    endtask

    initial begin
        repeat (2) @(posedge clk);
        #1 rst = 0;
        expect_led(0);
        repeat (4) @(posedge clk);
        #1 expect_led(0);
        @(posedge clk);
        #1 expect_led(1);
        repeat (5) @(posedge clk);
        #1 expect_led(0);
        if (errors == 0) $display("PASS");
        $finish;
    end
endmodule
