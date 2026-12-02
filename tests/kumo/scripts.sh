# Original NS2 cases, run with brush --noprofile --norc /work/scripts.sh.
export PATH=/bin
printf 'NS2 SCRIPT SUITE START\n'
fail() { printf 'NS2 FAIL: %s\n' "$1" >&2; exit 90; }
check() { [ "$2" = "$3" ] || fail "$1: <$2> != <$3>"; printf 'NS2 OK: %s\n' "$1"; }

check external "$(probe args 'two words' '' 'end')" '[two words]
[]
[end]'
check pipeline "$(printf 'alpha\nbeta\n' | probe cat | probe cat)" 'alpha
beta'
check builtin-tail "$(probe args first second | while read -r line; do printf 'got:%s\n' "$line"; done)" 'got:[first]
got:[second]'
check concurrent-large-pipeline "$(probe big | probe cat | probe count)" 131072

probe args first > /work/out.txt || fail redirect-write
probe args second >> /work/out.txt || fail redirect-append
check redirects "$(probe cat < /work/out.txt)" '[first]
[second]'
check merged-stderr "$(probe emit 2>&1)" 'out
err'
probe emit 3>&1 1>/work/error.txt 2>&3 3>&- > /work/output.txt 2>/work/swap.txt || fail fd-actions
check final-stdout "$(probe cat < /work/output.txt)" out
check final-stderr "$(probe cat < /work/swap.txt)" err
check swap "$( { probe emit 3>&1 1>&2 2>&3 3>&-; } 2>/work/swapped.txt)" err
check swapped-stdout "$(probe cat < /work/swapped.txt)" out
check fd-nine "$(probe fd 9 9>&1)" fd-ok
check fd-high "$(probe fd 63 63>&1)" fd-ok
check only-explicit-fds "$(probe fds 9>&1)" '0 1 2 9 '

check heredoc "$(probe cat <<'NS2_EOF'
literal $value
second line
NS2_EOF
)" 'literal $value
second line'
check substitution "prefix:$(probe args inner):suffix" 'prefix:[inner]:suffix'
probe status 7
check exit-status "$?" 7
result=unset
probe status 0 && result=and
probe status 3 || result="$result-or"
check and-or "$result" and-or
format_child() { probe args "$1"; }
check function "$(format_child function-value)" '[function-value]'
export NS2_VALUE='inherited value'
check export "$(probe env)" 'inherited value'
check prefix-env "$(NS2_VALUE=temporary probe env)" temporary
check prefix-preserves-parent "$NS2_VALUE" 'inherited value'
cd /work || fail cd
check child-cwd "$(probe cwd)" /work
check relative-program "$(./probe args relative)" '[relative]'
check relative-file "$(probe cat < out.txt)" '[first]
[second]'

# Repeated waits must release native child slots, including background jobs.
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
    probe status 0 || fail repeated-wait
done
probe status 12 &
wait %+
check background-wait "$?" 12
printf 'NS2 SCRIPT SUITE GREEN\n'
