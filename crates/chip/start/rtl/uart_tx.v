// Sends bytes over one wire: a start bit, eight bits with the lowest first, a stop bit.
module uart_tx #(
    parameter TICKS = 104  // clock ticks for one bit: 12 MHz / 115200
) (
    input  wire       clk,
    input  wire       rst,
    input  wire       send,   // high for one tick, while not busy
    input  wire [7:0] data,
    output wire       busy,
    output reg        tx
);
    reg [9:0]  shift;
    reg [3:0]  left;
    reg [15:0] count;

    assign busy = left != 0;

    always @(posedge clk) begin
        if (rst) begin
            tx    <= 1;
            left  <= 0;
            count <= 0;
            shift <= 10'h3ff;
        end else if (!busy) begin
            tx <= 1;
            if (send) begin
                shift <= {1'b1, data, 1'b0};
                left  <= 10;
                count <= 0;
            end
        end else begin
            tx <= shift[0];
            if (count == TICKS - 1) begin
                count <= 0;
                shift <= {1'b1, shift[9:1]};
                left  <= left - 1;
            end else begin
                count <= count + 1;
            end
        end
    end
endmodule
