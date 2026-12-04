[[ ${HISTFILE-} == "$_tmgr_dir/.zsh_history" ]] && HISTFILE=${TMGR_USER_ZDOTDIR:-$HOME}/.zsh_history
if [[ -r ${TMGR_USER_ZDOTDIR:-$HOME}/.zshrc ]]; then
  ZDOTDIR=${TMGR_USER_ZDOTDIR:-$HOME}
  source "$ZDOTDIR/.zshrc"
fi
ZDOTDIR=${TMGR_USER_ZDOTDIR:-$HOME}

if [[ -o interactive && ${TMGR_SHELL_INTEGRATION-} != 0 && -n ${_tmgr_nonce-} ]]; then
  _tmgr_enc() {
    local LC_ALL=C s=$1 c i
    REPLY=
    for (( i = 1; i <= ${#s}; i++ )); do
      c=$s[i]
      case $c in
        [A-Za-z0-9._~/-]) REPLY+=$c ;;
        *) printf -v c '%%%02X' "'$c"; REPLY+=$c ;;
      esac
    done
  }
  _tmgr_mark_b=$'%{\e]133;B;tmgr='$_tmgr_nonce$'\e\\%}'
  _tmgr_running=
  _tmgr_precmd_first() {
    local ret=$?
    if [[ -n $_tmgr_running ]]; then
      printf '\033]133;D;%s;tmgr=%s\033\\' $ret $_tmgr_nonce
      _tmgr_running=
    fi
    _tmgr_enc $PWD
    local sugg=
    (( ${+functions[_zsh_autosuggest_start]} )) && sugg=';sugg=1'
    printf '\033]133;A;tmgr=%s;cwd=%s%s\033\\' $_tmgr_nonce $REPLY $sugg
    return $ret
  }
  _tmgr_precmd_last() {
    local ret=$?
    [[ $PS1 == *$_tmgr_mark_b* ]] || PS1+=$_tmgr_mark_b
    return $ret
  }
  _tmgr_preexec() {
    _tmgr_running=1
    _tmgr_enc $1
    printf '\033]133;C;tmgr=%s;cmdline_url=%s\033\\' $_tmgr_nonce $REPLY
  }
  precmd_functions=(_tmgr_precmd_first ${precmd_functions:#_tmgr_precmd_(first|last)} _tmgr_precmd_last)
  preexec_functions=(${preexec_functions:#_tmgr_preexec} _tmgr_preexec)
fi
