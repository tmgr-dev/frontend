if [[ -n ${TMGR_SHELL_NONCE-} ]]; then
  typeset -g _tmgr_nonce=$TMGR_SHELL_NONCE
  unset TMGR_SHELL_NONCE
fi
typeset -g _tmgr_dir=$ZDOTDIR
if [[ -r ${TMGR_USER_ZDOTDIR:-$HOME}/.zshenv ]]; then
  ZDOTDIR=${TMGR_USER_ZDOTDIR:-$HOME}
  source "$ZDOTDIR/.zshenv"
  [[ $ZDOTDIR != ${TMGR_USER_ZDOTDIR:-$HOME} ]] && export TMGR_USER_ZDOTDIR=$ZDOTDIR
  ZDOTDIR=$_tmgr_dir
fi
