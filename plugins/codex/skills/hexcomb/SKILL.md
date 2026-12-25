---
name: hexcomb
description: Act on the review comments that the user wrote in Hexcomb. Use it when the user types $hexcomb or asks you to address their Hexcomb review.
---

The user reviews your changes in Hexcomb and writes comments on single lines.

1. The comments usually come with this message, beginning with "Please address these review comments". If they are there, go on with step 3.
2. If they are not there, run `hexcomb --status` in the project. It only reads, and prints JSON. The field `text` holds the comments, and `comments` holds their numbers. If `text` is empty, tell the user that there are no new comments, and stop.
3. Address each comment. The line numbers are from the moment the user wrote it, so find the place by the code that is quoted.
4. If you got the comments with `hexcomb --status`, run `hexcomb --sent <numbers>`, with commas between the numbers, so that they aren't offered again.
5. Say for each comment, in one line, what you did.
