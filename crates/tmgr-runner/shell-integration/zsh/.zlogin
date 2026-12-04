if [[ -r ${TMGR_USER_ZDOTDIR:-$HOME}/.zlogin ]]; then
  ZDOTDIR=${TMGR_USER_ZDOTDIR:-$HOME}
  source "$ZDOTDIR/.zlogin"
fi
