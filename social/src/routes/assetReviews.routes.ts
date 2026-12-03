/**
 * Asset reviews (`/api/asset-reviews`), kept in a Discord forum: read by anyone (the game's pull
 * requests check an asset they change), written by a reviewer holding the `asset-reviewer` role in
 * the reviewers' realm (the editor's accounts, not the players').
 */
import { Router, type IRouter } from 'express';

import { asyncHandler } from '../lib/asyncHandler.js';
import { assetReviewerAuth, requirePlayer } from '../middleware/auth.js';
import { validate } from '../middleware/validate.js';
import { assetReviewHistory, assetReviewList, writeAssetReview } from '../services/assetReviews.service.js';
import { assetReviewQuery, createAssetReviewBody } from './schemas.js';

/** Router for listing the assets reviewed, reading one's history and writing a review. */
export const assetReviewsRoutes: IRouter = Router();

/** GET / — Every asset that has a post in the forum, with where it stands. */
assetReviewsRoutes.get(
  '/',
  asyncHandler(async (_req, res) => {
    res.json(await assetReviewList());
  }),
);

/** GET /history?asset=res://… — Where one asset stands and the messages of its post. */
assetReviewsRoutes.get(
  '/history',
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
