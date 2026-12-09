#!/bin/bash
echo "Footer agent ready. Describe the change."
while IFS= read -r line; do
  echo "<footer>$line</footer>" >> index.html
  echo "Edited index.html: $line"
  echo "Waiting for your next request."
done
