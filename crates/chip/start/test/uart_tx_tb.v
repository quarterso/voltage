`timescale 1ns / 1ps
// Sends three bytes and reads them back from the wire, as the other side would.
module uart_tx_tb;
    localparam TICKS = 8;
    reg        clk  = 0;
    reg        rst  = 1;
    reg        send = 0;
    reg  [7:0] data = 0;
    wire       busy;
    wire       tx;
    reg  [7:0] got;
    integer    errors = 0;
    integer    i;

    uart_tx #(.TICKS(TICKS)) dut (.clk(clk), .rst(rst), .send(send), .data(data), .busy(busy), .tx(tx));

    always #5 clk = ~clk;

    task check(input [7:0] b);
        begin
            @(negedge clk) data = b;
            send = 1;
            @(negedge clk) send = 0;
            wait (tx == 0);
            #(TICKS * 15);  // to the middle of the first bit
            for (i = 0; i < 8; i = i + 1) begin
                got[i] = tx;
                #(TICKS * 10);
            end
            if (tx !== 1) begin
                errors = errors + 1;
                $error("no stop bit after %h", b);
            end
            if (got !== b) begin
                errors = errors + 1;
                $error("sent %h, read %h", b, got);
            end
            wait (!busy);
        end
    endtask

    initial begin
        repeat (3) @(negedge clk);
        rst = 0;
        check(8'h55);
        check(8'h00);
        check("Q");
        if (errors == 0) $display("PASS: 3 bytes");
        $finish;
    end
endmodule
