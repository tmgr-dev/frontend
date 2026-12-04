if [[ -r ${TMGR_USER_ZDOTDIR:-$HOME}/.zprofile ]]; then
  ZDOTDIR=${TMGR_USER_ZDOTDIR:-$HOME}
  source "$ZDOTDIR/.zprofile"
  ZDOTDIR=$_tmgr_dir
fi
