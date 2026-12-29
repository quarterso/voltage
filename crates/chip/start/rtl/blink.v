// A light that goes on and off: the first design for any board.
module blink #(
    parameter TICKS = 12_000_000  // clock ticks for half a blink
) (
    input  wire clk,
    input  wire rst,
    output reg  led
);
    reg [31:0] count;

    always @(posedge clk) begin
        if (rst) begin
            count <= 0;
            led   <= 0;
        end else if (count == TICKS - 1) begin
            count <= 0;
            led   <= ~led;
        end else begin
            count <= count + 1;
        end
    end
endmodule
