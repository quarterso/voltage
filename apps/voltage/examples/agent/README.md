# Voltage for your agent

`voltage mcp --root FOLDER` lets Claude Code, Codex or any other MCP client use Voltage. Read only: it writes no file, starts no program, opens no network connection, and reads only below FOLDER.

1. Find the file `voltage` (on Windows `voltage.exe`), from a package or from a build.
2. Choose the folder that the agent may read: your project. Nothing outside it is read. Links that lead out of it are refused.
3. Claude Code: `claude mcp add voltage -- voltage mcp --root /path/to/project`
4. Codex: `codex mcp add voltage -- voltage mcp --root /path/to/project`
5. A different client: add a server with the command `voltage` and the arguments `mcp --root /path/to/project`, over standard input and output.
6. The nine tools are `voltage_list_files`, `voltage_read_schematic`, `voltage_board_check`, `voltage_bench_check`, `voltage_check_drawing`, `voltage_compare_boms`, `voltage_measure_capture`, `voltage_list_calculators` and `voltage_calculate`.
7. Every answer has a reason, and says what was cut when it was long. The four checks (`voltage_board_check`, `voltage_bench_check`, `voltage_check_drawing`, `voltage_compare_boms`) give PASS, FAIL or Not checked, and so does a calculator that has a limit. The verdict is null: `voltage_list_files`, `voltage_read_schematic`, `voltage_measure_capture`, `voltage_list_calculators`, and `voltage_calculate` for a calculator without a limit. A schematic that could not be simulated is Not checked. The sha256 is null: `voltage_list_files`, `voltage_list_calculators`, `voltage_calculate`. Every other answer has a SHA-256. It covers every file that was read: for `voltage_read_schematic` also the other sheets and the model files, and for `voltage_check_drawing` also the model files, the limits file that you named and `NAME.limits.txt` beside the drawing.
8. A wrong argument gives an error that names the argument and what is allowed.

Question to try: "Which files in this folder can Voltage read, and does the KiCad project pass its board check? Say what was not checked."

Limits: this server does not read a file above 64 MB (the `voltage` commands and the window read up to 2 GB, `voltage converter` up to 1 GB), and a simulation is stopped after 2 minutes. Neither gives a verdict.

No real agent has been tried yet. The tests talk to the server as a client does (initialize, tools/list, tools/call). The two commands in steps 3 and 4 were written from memory and were not run. If one is refused, see the help of your client for adding a server over standard input and output.
