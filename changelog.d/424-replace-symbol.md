- **Replacing a placed symbol (#424):** `update_symbol` with `symbol` draws a placed
  symbol with another symbol of the library, for example a PLC input of the library
  with one of your own. Its device tag, designation (PLC address, terminal number),
  function text, connection point designations, placed properties and parts stay, and
  the wires at its connection points follow those of the new symbol in their order;
  connection points it does not have leave their wires open. A function definition
  that does not fit the new symbol is cleared. Device boxes are not exchanged. In the
  editor the command is in the *Plugin commands* pane.
