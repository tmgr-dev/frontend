if set -q TMGR_SHELL_NONCE
    set -g __tmgr_nonce $TMGR_SHELL_NONCE
    set -e TMGR_SHELL_NONCE
end

if status is-interactive; and test "$TMGR_SHELL_INTEGRATION" != 0; and set -q __tmgr_nonce
    set -g __tmgr_running 0

    function __tmgr_enc
        string escape --style=url -- $argv[1] | string replace -a '%2F' '/'
    end

    function __tmgr_postexec --on-event fish_postexec
        set -l ret $status
        if test $__tmgr_running = 1
            printf '\033]133;D;%s;tmgr=%s\033\\' $ret $__tmgr_nonce
            set -g __tmgr_running 0
        end
    end

    function __tmgr_preexec --on-event fish_preexec
        set -g __tmgr_running 1
        printf '\033]133;C;tmgr=%s;cmdline_url=%s\033\\' $__tmgr_nonce (__tmgr_enc "$argv[1]")
    end

    function __tmgr_prompt_event --on-event fish_prompt
        printf '\033]133;A;tmgr=%s;cwd=%s\033\\' $__tmgr_nonce (__tmgr_enc "$PWD")
    end

    if functions -q fish_prompt
        functions -c fish_prompt __tmgr_orig_fish_prompt
        function fish_prompt
            __tmgr_orig_fish_prompt
            printf '\033]133;B;tmgr=%s\033\\' $__tmgr_nonce
        end
    end
end
