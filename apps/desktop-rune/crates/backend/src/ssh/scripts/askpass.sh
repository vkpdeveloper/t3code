#!/bin/sh
# ssh runs this for a password. T3 Code asks in its own window and passes the answer in the
# environment, so no other dialog ever opens.
if [ "${T3_SSH_AUTH_SECRET+x}" = "x" ]; then
  printf "%s\n" "$T3_SSH_AUTH_SECRET"
  exit 0
fi
printf 'T3 Code ssh-askpass invoked without T3_SSH_AUTH_SECRET.\n' >&2
exit 1
