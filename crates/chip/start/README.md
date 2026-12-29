# A chip design to begin with

- `rtl/` holds the design: a light that blinks, and a sender for a serial line.
- `test/` holds a test for each. Open the folder in Voltage and press **Run all**.

In `rtl/uart_tx.v`, change `{1'b1, data, 1'b0}` to `{1'b1, ~data, 1'b0}` and run it again: the test says what is wrong, and the waves show where.
