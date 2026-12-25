clear
for i in 0 1 2 3 4 5 6 7; do printf '\033[4%sm  \033[10%sm  ' $i $i; done; printf '\033[0m  '
i=0; while [ $i -lt 72 ]; do printf '\033[48;2;%d;%d;200m ' $((i * 3)) $((220 - i * 3)); i=$((i + 1)); done; printf '\033[0m\n'
printf '\033[1mbold\033[0m \033[2mdim\033[0m \033[3mitalic\033[0m \033[4munderline\033[0m \033[4:3;58;5;9mcurly\033[0m \033[4:2mdouble\033[0m \033[9mstruck\033[0m \033[7minverse\033[0m \033[1;31mred\033[0m \033[38;5;208morange\033[0m \033[8mhidden\033[0m|\n'
printf '漢字 かな 한국어 | e\314\201 n\314\203 | 👍 👩‍💻 🇮🇳 | -> != ===\n'
printf '┌──────┬──────┐ ╔══════╦══════╗ ╭──────╮ ┏━━━━━━┓\n│ abc  │ def  │ ║ abc  ║ def  ║ │ round│ ┃ heavy┃\n├──────┼──────┤ ╠══════╬══════╣ ╰──────╯ ┗━━━━━━┛\n└──────┴──────┘ ╚══════╩══════╝ ▁▂▃▄▅▆▇█ ░▒▓ ⠿⣿ ▖▗▘▙\n'
printf '\033]8;;https://example.com\033\\a marked link\033]8;;\033\\ and https://example.com/plain\n'
