/**
 * Asset reviews (`/api/asset-reviews`), kept in a Discord forum. Where every asset stands (its status,
 * its post) is read by anyone: the game's pull requests check an asset they change. What was said of
 * one (its post's messages, the team's words in Discord among them) and writing take an account of
 * the reviewers' realm (the editor's accounts, not the players'): `asset-viewer` or `asset-reviewer`
 * to read, `asset-reviewer` to write.
 */
import { Router, type IRouter, type NextFunction, type Request, type Response } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { HttpError } from '../lib/httpError.js';
import { assetReviewerAuth, requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import {
  ASSET_REVIEWER_ROLE,
  ASSET_VIEWER_ROLE,
  assetReviewHistory,
  assetReviewList,
  writeAssetReview,
} from '../services/assetReviews.service.js';
import { assetReviewQuery, createAssetReviewBody } from './schemas.js';

/** Router for listing the assets reviewed, reading one's history and writing a review. */
export const assetReviewsRoutes: IRouter = Router();

/** Requires (after `assetReviewerAuth`) a role that may read an asset's history. */
function requireReader(req: Request, _res: Response, next: NextFunction): void {
  const roles = req.player?.roles ?? [];
  if (!roles.includes(ASSET_VIEWER_ROLE) && !roles.includes(ASSET_REVIEWER_ROLE)) {
    next(new HttpError(403, 'ASSET_REVIEWS_READ_FORBIDDEN',
      `Reading an asset's history takes the ${ASSET_VIEWER_ROLE} or ${ASSET_REVIEWER_ROLE} role`));
    return;
  }
  next();
}

/** GET / — Every asset that has a post in the forum, with where it stands (no message: public). */
assetReviewsRoutes.get(
  '/',
  asyncHandler(async (_req, res) => {
    res.json(await assetReviewList());
  }),
);

/**
 * GET /history?asset=res://… — Where one asset stands and the messages of its post: an account of the
 * reviewers' realm with `asset-viewer` or `asset-reviewer`, the team's words in Discord being in it.
 */
assetReviewsRoutes.get(
  '/history',
  assetReviewerAuth,
  requireReader,
  validate(assetReviewQuery, 'query'),
  asyncHandler(async (req, res) => {
    res.json(await assetReviewHistory(String(req.query.asset)));
  }),
);

/**
 * POST / — Write a decision or a comment on an asset's post (role `asset-reviewer`), with a token of
 * the reviewers' own realm (the editor's), never a player's: no sanction to check there.
 */
assetReviewsRoutes.post(
  '/',
  assetReviewerAuth,
  validate(createAssetReviewBody),
  asyncHandler(async (req, res) => {
    res.status(201).json(await writeAssetReview(requirePlayer(req), req.body));
  }),
);
